'use strict';
// Una sola forma de encontrar carpetas para la app, el MCP y Voxi.
//
// Instalado (instalador o portable nuevo):
//   <raíz>/VS Voxi.exe
//   <raíz>/resources/app/        código Electron (este repositorio)
//   <raíz>/engine/               motor Python (antes LQTAC_VS): app/, config/, tools/, runtime/
//   <raíz>/components/           marcas de los componentes opcionales instalados
//   <raíz>/voxi/                 IA de Voxi (llama-server + modelo GGUF), opcional
//   <raíz>/data/                 proyectos, salidas, STT, MCP
//
// Desarrollo: el motor sigue en ..\LQTAC_VS y los datos en <repo>/data.
// El portable antiguo (resources/LQTAC_VS) también se reconoce.
const fs = require('node:fs');
const path = require('node:path');

function installRootFor(appRoot) {
  return path.basename(path.dirname(appRoot)).toLowerCase() === 'resources' ? path.resolve(appRoot, '..', '..') : appRoot;
}

function resolveLayout({ appRoot, env = process.env } = {}) {
  appRoot = path.resolve(appRoot || path.join(__dirname, '..'));
  const installRoot = installRootFor(appRoot);
  const packaged = installRoot !== appRoot;
  const candidates = [
    env.LQTAC_VOICE_SOURCE_ROOT,
    path.join(installRoot, 'engine'),
    path.join(installRoot, 'resources', 'LQTAC_VS'),
    path.join(installRoot, 'LQTAC_VS'),
    path.resolve(appRoot, '..', 'LQTAC_VS'),
    path.resolve(appRoot, '..', '..', 'LQTAC_VS')
  ].filter(Boolean);
  const sourceRoot = candidates.find(candidate => fs.existsSync(candidate)) || candidates[1];
  const engineInstalled = path.resolve(sourceRoot) === path.resolve(installRoot, 'engine');
  const dataRoot = env.LQTAC_VOICE_DATA_ROOT
    || (env.LQTAC_VOICE_OUTPUT_ROOT ? path.dirname(env.LQTAC_VOICE_OUTPUT_ROOT) : path.join(installRoot, 'data'));
  return {
    appRoot,
    installRoot,
    packaged,
    engineInstalled,
    sourceRoot,
    bridgeScript: path.join(appRoot, 'backend', 'voice_bridge.py'),
    dataRoot,
    outputRoot: env.LQTAC_VOICE_OUTPUT_ROOT || path.join(dataRoot, 'outputs'),
    projectsRoot: env.LQTAC_VOICE_PROJECTS_ROOT || path.join(dataRoot, 'projects'),
    sttRoot: env.LQTAC_STT_ROOT || path.join(dataRoot, 'stt'),
    mcpRoot: path.join(dataRoot, 'mcp'),
    voxiDataRoot: path.join(dataRoot, 'voxi'),
    componentsRoot: path.join(installRoot, 'components'),
    voxiRoot: env.VOXI_ROOT || path.join(installRoot, 'voxi'),
    // Solo el motor instalado guarda sus modelos de Hugging Face dentro de la app (así se desinstalan con ella);
    // en desarrollo se respeta la caché del usuario para no volver a descargar nada.
    hfHome: engineInstalled ? path.join(sourceRoot, 'runtime', 'hf_cache') : null
  };
}

function pythonCandidates(sourceRoot) {
  return [
    path.join(sourceRoot, 'runtime', '.venv', 'Scripts', 'python.exe'),
    path.join(sourceRoot, 'tools', 'python', 'Python311', 'python.exe'),
    path.join(sourceRoot, 'tools', 'python', 'Python312', 'python.exe'),
    // Linux/macOS solo para pruebas y desarrollo.
    path.join(sourceRoot, 'runtime', '.venv', 'bin', 'python3')
  ];
}

function pythonExecutable(sourceRoot) {
  const executable = pythonCandidates(sourceRoot).find(candidate => fs.existsSync(candidate));
  if (!executable) throw new Error(`No se encuentra el motor Python. Carpeta buscada: ${sourceRoot}`);
  return executable;
}

// Un venv guarda en pyvenv.cfg la ruta absoluta del Python con el que se creó. Al instalar los componentes
// en otra carpeta esa ruta deja de existir y el venv no arranca: se corrige hacia el Python del propio motor.
function repairVenvHomes(sourceRoot) {
  const runtime = path.join(sourceRoot, 'runtime');
  const fixed = [];
  let entries = [];
  try { entries = fs.readdirSync(runtime, { withFileTypes: true }); } catch (_) { return fixed; }
  for (const entry of entries) {
    if (!entry.isDirectory() || !entry.name.startsWith('.venv')) continue;
    const cfg = path.join(runtime, entry.name, 'pyvenv.cfg');
    let text;
    try { text = fs.readFileSync(cfg, 'utf8'); } catch (_) { continue; }
    const version = (text.match(/^\s*version(?:_info)?\s*=\s*(\d+)\.(\d+)/m) || []).slice(1).join('');
    if (!version) continue;
    const home = path.join(sourceRoot, 'tools', 'python', `Python${version}`);
    if (!fs.existsSync(path.join(home, 'python.exe'))) continue;
    const current = (text.match(/^\s*home\s*=\s*(.+?)\s*$/m) || [])[1];
    if (current && path.resolve(current) === path.resolve(home)) continue;
    const next = text
      .replace(/^(\s*home\s*=\s*).*$/m, `$1${home}`)
      .replace(/^(\s*executable\s*=\s*).*$/m, `$1${path.join(home, 'python.exe')}`)
      .replace(/^(\s*command\s*=\s*)(\S+)(.*)$/m, (_m, a, _exe, rest) => `${a}${path.join(home, 'python.exe')}${rest.replace(/-m venv .*$/, `-m venv ${path.join(runtime, entry.name)}`)}`);
    fs.writeFileSync(cfg, next, 'utf8');
    fixed.push(entry.name);
  }
  return fixed;
}

module.exports = { installRootFor, resolveLayout, pythonCandidates, pythonExecutable, repairVenvHomes };
