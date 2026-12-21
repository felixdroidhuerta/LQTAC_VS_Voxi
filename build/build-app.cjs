#!/usr/bin/env node
'use strict';
// Construye la carpeta de la aplicación (portable y base del instalador) en release-output/VS_Voxi.
//
//   node build/build-app.cjs [--engine <ruta a LQTAC_VS>] [--out <carpeta>] [--no-engine] [--clean]
//
// Frente al BUILD_PORTABLE.ps1 de VS Electron:
//  - Es incremental: solo copia lo que ha cambiado (tamaño o fecha) y borra lo que sobra. Una recompilación
//    tras tocar la interfaz tarda segundos y no vuelve a copiar el motor.
//  - Copia el motor con una lista de lo necesario: nada de modelos pesados, venvs opcionales, descargas,
//    registros, ffplay ni perfiles/muestras personales. Los modelos van aparte como componentes opcionales.
//  - Quita de Electron los idiomas que no se usan y la app por defecto.
//  - No necesita una carpeta concreta de Documentos y no falla si la salida ya existe.
const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '..');
const args = process.argv.slice(2);
const option = (name, fallback) => { const index = args.indexOf(name); return index >= 0 && args[index + 1] ? path.resolve(args[index + 1]) : fallback; };
const flag = name => args.includes(name);
const OUT = option('--out', path.join(ROOT, 'release-output', 'VS_Voxi'));
const ENGINE = option('--engine', process.env.LQTAC_VOICE_SOURCE_ROOT || path.resolve(ROOT, '..', 'LQTAC_VS'));
const PACKAGE = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
const EXE_NAME = 'VS Voxi.exe';
const KEEP_LOCALES = new Set(['es.pak', 'es-419.pak', 'en-US.pak']);
const stats = { copied: 0, kept: 0, removed: 0, bytes: 0 };

// ---------- copia incremental ----------
function sameFile(source, target) {
  try { const a = fs.statSync(source), b = fs.statSync(target); return a.size === b.size && Math.abs(a.mtimeMs - b.mtimeMs) < 2000; } catch (_) { return false; }
}
function copyFile(source, target) {
  if (sameFile(source, target)) { stats.kept++; return; }
  fs.mkdirSync(path.dirname(target), { recursive: true });
  fs.copyFileSync(source, target);
  const stat = fs.statSync(source);
  fs.utimesSync(target, stat.atime, stat.mtime);
  stats.copied++; stats.bytes += stat.size;
}
// Refleja source en target: copia lo nuevo y borra lo que ya no existe en el origen (o no pasa el filtro),
// salvo lo que protect() conserve (datos del usuario dentro de un portable ya usado).
function mirror(source, target, accept = () => true, relative = '', protect = () => false) {
  const wanted = new Set();
  for (const entry of fs.readdirSync(source, { withFileTypes: true })) {
    const rel = relative ? `${relative}/${entry.name}` : entry.name;
    if (!accept(rel, entry)) continue;
    wanted.add(entry.name);
    const from = path.join(source, entry.name), to = path.join(target, entry.name);
    if (entry.isDirectory()) { fs.mkdirSync(to, { recursive: true }); mirror(from, to, accept, rel, protect); }
    else if (entry.isFile()) copyFile(from, to);
  }
  if (fs.existsSync(target)) for (const entry of fs.readdirSync(target)) {
    if (wanted.has(entry) || protect(relative ? `${relative}/${entry}` : entry)) continue;
    fs.rmSync(path.join(target, entry), { recursive: true, force: true }); stats.removed++;
  }
}
function folderSize(folder) {
  let total = 0;
  for (const entry of fs.readdirSync(folder, { withFileTypes: true })) {
    const file = path.join(folder, entry.name);
    total += entry.isDirectory() ? folderSize(file) : entry.isFile() ? fs.statSync(file).size : 0;
  }
  return total;
}
const mb = bytes => (bytes / 1048576).toFixed(1) + ' MB';

// ---------- 1. Electron ----------
function electronDist() {
  const candidates = [path.join(ROOT, 'node_modules', 'electron', 'dist')];
  try { candidates.push(path.join(path.dirname(require.resolve('electron/package.json', { paths: [ROOT] })), 'dist')); } catch (_) {}
  const found = candidates.find(candidate => fs.existsSync(candidate));
  if (!found) throw new Error('No se encuentra Electron. Ejecuta antes: pnpm install');
  return found;
}
function buildElectron() {
  const dist = electronDist();
  const isWindows = fs.existsSync(path.join(dist, 'electron.exe'));
  const executable = isWindows ? 'electron.exe' : 'electron';
  const accept = rel => {
    if (rel === executable || rel === 'resources/default_app.asar' || rel === 'resources/app') return false;
    if (rel.startsWith('locales/') && !KEEP_LOCALES.has(rel.slice(8))) return false;
    return true;
  };
  fs.mkdirSync(OUT, { recursive: true });
  for (const entry of fs.readdirSync(dist, { withFileTypes: true })) {
    if (entry.name === 'resources') continue;
    if (!accept(entry.name)) continue;
    const from = path.join(dist, entry.name), to = path.join(OUT, entry.name);
    if (entry.isDirectory()) { fs.mkdirSync(to, { recursive: true }); mirror(from, to, rel => accept(`${entry.name}/${rel}`), ''); }
    else copyFile(from, to);
  }
  fs.mkdirSync(path.join(OUT, 'resources'), { recursive: true });
  for (const entry of fs.readdirSync(path.join(dist, 'resources'))) if (accept(`resources/${entry}`)) copyFile(path.join(dist, 'resources', entry), path.join(OUT, 'resources', entry));
  copyFile(path.join(dist, executable), path.join(OUT, isWindows ? EXE_NAME : 'VS Voxi'));
  return isWindows;
}

// ---------- 2. Código de la app ----------
const APP_ENTRIES = ['main.cjs', 'preload.cjs', 'core', 'mcp', 'backend', 'src', 'assets'];
const SKIP_ASSETS = new Set(['manual-local.md']);
function buildApp() {
  const target = path.join(OUT, 'resources', 'app');
  fs.mkdirSync(target, { recursive: true });
  const accept = (rel, entry) => {
    const top = rel.split('/')[0];
    if (!APP_ENTRIES.includes(top)) return false;
    if (/(^|\/)(__pycache__|\.DS_Store)$|\.pyc$/.test(rel)) return false;
    if (top === 'assets' && entry.isFile() && SKIP_ASSETS.has(path.basename(rel))) return false;
    return true;
  };
  mirror(ROOT, target, accept, '', rel => rel === 'package.json');
  // package.json mínimo: sin dependencias de desarrollo ni scripts.
  const slim = JSON.stringify({ name: PACKAGE.name, productName: PACKAGE.productName, version: PACKAGE.version, description: PACKAGE.description, main: PACKAGE.main, private: true }, null, 2);
  const file = path.join(target, 'package.json');
  if (!fs.existsSync(file) || fs.readFileSync(file, 'utf8') !== slim) { fs.writeFileSync(file, slim); stats.copied++; }
}

// ---------- 3. Motor Python base (sin modelos) ----------
// Lo opcional (venv de Qwen y MeloTTS, Python 3.12, OpenVoice, STT, modelos) lo empaqueta build-components.ps1.
const ENGINE_INCLUDE = ['app/', 'config/', 'data/assets/', 'data/effects_presets/', 'tools/ffmpeg/bin/', 'tools/ffmpeg/LICENSE.txt', 'tools/sox/', 'tools/python/Python311/', 'runtime/.venv/'];
const ENGINE_EXCLUDE = [/(^|\/)__pycache__\//, /\.pyc$/, /^tools\/ffmpeg\/bin\/ffplay\.exe$/, /^config\/voice_profiles\.json$/, /^data\/voice_samples\//, /\.log$/];
function buildEngine() {
  if (!fs.existsSync(path.join(ENGINE, 'app')) || !fs.existsSync(path.join(ENGINE, 'runtime'))) throw new Error(`No se encuentra el motor Python (LQTAC_VS) en ${ENGINE}. Indica su ruta con --engine.`);
  const target = path.join(OUT, 'engine');
  const accept = (rel, entry) => {
    const probe = entry.isDirectory() ? rel + '/' : rel;
    if (ENGINE_EXCLUDE.some(re => re.test(probe))) return false;
    // Una carpeta se recorre si está incluida o si contiene algo incluido (p. ej. tools/ para llegar a tools/sox/).
    return ENGINE_INCLUDE.some(prefix => probe.startsWith(prefix) || (entry.isDirectory() && prefix.startsWith(probe)));
  };
  // Nunca se borran los perfiles, las muestras de voz ni lo que instalan los componentes opcionales.
  const PROTECTED = [/^config\/voice_profiles\.json$/, /^data\/voice_samples$/, /^runtime\/(\.venv_|hf_cache|openvoice|\.nltk_data)/, /^tools\/python\/Python312$/];
  mirror(ENGINE, target, accept, '', rel => PROTECTED.some(re => re.test(rel)));
  // Perfiles vacíos: cada persona crea los suyos. No se tocan si ya existen (portable actualizado).
  const profiles = path.join(target, 'config', 'voice_profiles.json');
  if (!fs.existsSync(profiles)) fs.writeFileSync(profiles, '{}\n');
  fs.mkdirSync(path.join(target, 'data', 'voice_samples'), { recursive: true });
  for (const required of ['tools/ffmpeg/bin/ffmpeg.exe', 'tools/python/Python311/python.exe', 'runtime/.venv/Scripts/python.exe']) {
    if (!fs.existsSync(path.join(target, ...required.split('/')))) console.warn(`Aviso: falta engine/${required}; el motor base no funcionará sin él.`);
  }
}

// ---------- 4. Extras ----------
function writeExtras(isWindows) {
  fs.writeFileSync(path.join(OUT, 'VS_VOXI_MCP.cmd'), '@echo off\r\nsetlocal\r\nset "ELECTRON_RUN_AS_NODE=1"\r\n"%~dp0VS Voxi.exe" "%~dp0resources\\app\\mcp\\server.cjs"\r\n');
  fs.writeFileSync(path.join(OUT, 'LEEME.txt'), [
    `VS Voxi ${PACKAGE.version} · Voice Studio by LQTAC`,
    '',
    'Abre "VS Voxi.exe". Esta carpeta funciona también como portable: cópiala entera para llevártela.',
    'Los componentes pesados (clonación, TTS local, STT e IA de Voxi) se instalan desde',
    'Configuración → Componentes y quedan dentro de esta misma carpeta.',
    'Tus proyectos y audios están en la carpeta data.'
  ].join('\r\n'));
  fs.writeFileSync(path.join(OUT, 'build-info.json'), JSON.stringify({ version: PACKAGE.version, builtAt: new Date().toISOString(), engine: fs.existsSync(path.join(OUT, 'engine')) }, null, 2));
  if (isWindows) {
    try {
      const rcedit = require.resolve('rcedit', { paths: [ROOT] });
      const run = require(rcedit);
      return Promise.resolve(run(path.join(OUT, EXE_NAME), {
        icon: path.join(ROOT, 'assets', 'voxi-icon.ico'),
        'file-version': PACKAGE.version, 'product-version': PACKAGE.version,
        'version-string': { ProductName: 'VS Voxi', FileDescription: 'VS Voxi · Voice Studio by LQTAC', CompanyName: 'LoQueTengoAquiColgado', LegalCopyright: 'LoQueTengoAquiColgado', OriginalFilename: EXE_NAME, InternalName: 'VS Voxi' }
      })).catch(error => console.warn('No se pudo poner el icono al EXE:', error.message));
    } catch (_) { console.warn('rcedit no está instalado: el EXE conserva el icono de Electron (pnpm install lo añade).'); }
  }
  return Promise.resolve();
}

(async () => {
  const started = Date.now();
  if (flag('--clean')) fs.rmSync(OUT, { recursive: true, force: true });
  console.log(`VS Voxi ${PACKAGE.version} → ${OUT}`);
  const isWindows = buildElectron();
  buildApp();
  if (flag('--no-engine')) console.log('Motor Python: sin cambios (--no-engine).');
  else buildEngine();
  await writeExtras(isWindows);
  console.log(`Copiados ${stats.copied} archivos (${mb(stats.bytes)}), sin cambios ${stats.kept}, retirados ${stats.removed}.`);
  console.log(`Tamaño de la carpeta: ${mb(folderSize(OUT))} · ${((Date.now() - started) / 1000).toFixed(1)} s`);
})().catch(error => { console.error('Error:', error.message); process.exit(1); });
