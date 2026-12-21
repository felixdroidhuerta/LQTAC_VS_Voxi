'use strict';
// Componentes pesados opcionales (clonación, TTS local, STT e IA de Voxi).
// No van en el instalador: se descargan de las Releases de GitHub (etiqueta components-vX.Y.Z) con un manifiesto
// components.json y cada paquete ZIP en partes (GitHub limita cada archivo a 2 GiB). Se comprueba el SHA-256 de cada
// parte y del total, se descomprime en una carpeta temporal y solo entonces se sustituye lo instalado.
// Lo usan el instalador (VS Voxi.exe --install-components=…) y Configuración → Componentes. Nada se ejecuta al instalar.
const fs = require('node:fs');
const fsp = require('node:fs/promises');
const path = require('node:path');
const crypto = require('node:crypto');
const { execFile } = require('node:child_process');
const { repairVenvHomes } = require('./paths.cjs');

const REPOSITORY = 'felixdroidhuerta/LQTAC_VS_Voxi';
const TAG_PREFIX = 'components-v';
const MANIFEST = 'components.json';
const ALLOWED_HOSTS = /(^|\.)(github\.com|githubusercontent\.com)$/i;
// Solo estas carpetas pueden recibir un componente: nunca proyectos, perfiles ni el código de la app.
const ALLOWED_PREFIXES = ['engine/runtime/.venv_', 'engine/runtime/hf_cache/', 'engine/runtime/openvoice/', 'engine/runtime/.nltk_data', 'engine/tools/python/Python', 'data/stt/', 'voxi/'];

const CATALOG = [
  { id: 'qwen', title: 'Qwen3 TTS y clonación de voz', description: 'Motor local Qwen3-TTS (voces y estilos) y clonador Qwen3 Base. Necesario para el Clonador.', check: 'engine/runtime/.venv_qwen/Scripts/python.exe', approxSize: '4,5 GB' },
  { id: 'melo', title: 'MeloTTS y OpenVoice V2', description: 'Voces locales MeloTTS y clonación OpenVoice V2.', check: 'engine/runtime/.venv_melo/Scripts/python.exe', approxSize: '3,5 GB' },
  { id: 'stt', title: 'Transcripción local (STT)', description: 'Whisper.cpp y faster-whisper con el modelo small.', check: 'data/stt/bin/Release/whisper-cli.exe', approxSize: '1 GB' },
  { id: 'voxi', title: 'IA de Voxi', description: 'llama.cpp y un modelo Qwen3 pequeño para hablar con Voxi por escrito, sin conexión.', check: 'voxi/voxi.json', approxSize: '1,3 GB' }
];

function compareVersions(a, b) {
  const pa = String(a).split(/[.-]/).map(n => parseInt(n, 10) || 0), pb = String(b).split(/[.-]/).map(n => parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) { const d = (pa[i] || 0) - (pb[i] || 0); if (d) return Math.sign(d); }
  return 0;
}
const isSha = value => /^[0-9a-f]{64}$/i.test(value || '');
const isSize = value => Number.isSafeInteger(value) && value > 0;
function safeRelative(value) {
  if (typeof value !== 'string' || !value || path.isAbsolute(value) || /^[a-z]:/i.test(value)) return null;
  const normal = value.replace(/\\/g, '/').replace(/\/+$/, '');
  if (normal.split('/').some(part => part === '..' || part === '.' || part === '')) return null;
  return ALLOWED_PREFIXES.some(prefix => normal.startsWith(prefix) || normal + '/' === prefix) ? normal : null;
}

// Valida el manifiesto publicado. Cualquier dato raro invalida el componente entero.
function validateManifest(manifest) {
  if (!manifest || manifest.schema !== 'vs-voxi.components.v1' || !Array.isArray(manifest.components)) throw new Error('Manifiesto de componentes no válido');
  return manifest.components.map(item => {
    const known = CATALOG.find(entry => entry.id === item?.id);
    if (!known) throw new Error('Componente desconocido en el manifiesto: ' + item?.id);
    if (typeof item.version !== 'string' || !isSha(item.sha256) || !isSize(item.size) || !Array.isArray(item.parts) || !item.parts.length || item.parts.length > 32) throw new Error('Datos no válidos para ' + item.id);
    if (!item.parts.every(part => typeof part?.name === 'string' && /^[\w.-]+$/.test(part.name) && isSha(part.sha256) && isSize(part.size))) throw new Error('Partes no válidas para ' + item.id);
    if (item.parts.reduce((total, part) => total + part.size, 0) !== item.size) throw new Error('El tamaño de ' + item.id + ' no coincide con sus partes');
    const paths = (Array.isArray(item.paths) ? item.paths : []).map(safeRelative);
    if (!paths.length || paths.some(p => !p)) throw new Error('Rutas no permitidas en ' + item.id);
    return { id: item.id, title: known.title, version: item.version, size: item.size, installedSize: Number(item.installedSize) || null, sha256: item.sha256.toLowerCase(), parts: item.parts.map(p => ({ ...p, sha256: p.sha256.toLowerCase() })), paths };
  });
}

function createComponentService({ layout, appVersion = '0.0.0', http = (url, options) => fetch(url, options), beforeReplace = async () => {}, repository = REPOSITORY, tarCommand } = {}) {
  const root = layout.installRoot;
  const markers = layout.componentsRoot;
  let job = null;

  const abs = relative => path.join(root, ...relative.split('/'));
  function marker(id) { try { return JSON.parse(fs.readFileSync(path.join(markers, id + '.json'), 'utf8')); } catch (_) { return null; } }
  function status() {
    return {
      busy: job ? { ids: job.ids, current: job.current } : null,
      components: CATALOG.map(entry => {
        const info = marker(entry.id);
        const present = fs.existsSync(abs(entry.check));
        return { ...entry, installed: present, managed: !!info, version: info?.version || null, installedAt: info?.installedAt || null };
      })
    };
  }

  const checkUrl = url => { const u = new URL(url); if (u.protocol !== 'https:' || !ALLOWED_HOSTS.test(u.hostname)) throw new Error('Origen de descarga no permitido: ' + u.hostname); return u.href; };
  async function getJson(url, signal) {
    const response = await http(checkUrl(url), { signal, headers: { Accept: 'application/vnd.github+json', 'User-Agent': 'VS-Voxi' } });
    if (!response.ok) throw new Error(`GitHub respondió ${response.status} al consultar los componentes`);
    return response.json();
  }
  async function check(signal) {
    const releases = await getJson(`https://api.github.com/repos/${repository}/releases?per_page=50`, signal);
    const candidates = releases.filter(r => !r.draft && !r.prerelease && String(r.tag_name).startsWith(TAG_PREFIX))
      .sort((a, b) => compareVersions(b.tag_name.slice(TAG_PREFIX.length), a.tag_name.slice(TAG_PREFIX.length)));
    for (const release of candidates) {
      const asset = release.assets.find(a => a.name === MANIFEST); if (!asset) continue;
      const manifest = await getJson(asset.browser_download_url, signal);
      const components = validateManifest(manifest).map(item => ({
        ...item,
        parts: item.parts.map(part => {
          const found = release.assets.find(a => a.name === part.name);
          if (!found) throw new Error('La publicación no contiene ' + part.name);
          if (found.size !== part.size) throw new Error('El tamaño publicado de ' + part.name + ' no coincide con el manifiesto');
          return { ...part, url: found.browser_download_url };
        })
      }));
      const compatible = !manifest.minAppVersion || compareVersions(appVersion, manifest.minAppVersion) >= 0;
      return { available: true, tag: release.tag_name, compatible, minAppVersion: manifest.minAppVersion || null, components };
    }
    return { available: false, reason: 'Todavía no hay componentes publicados en GitHub.' };
  }

  async function freeSpace() { try { const s = await fsp.statfs(root); return s.bavail * s.bsize; } catch (_) { return Infinity; } }
  function extract(zip, destination, signal) {
    const tar = tarCommand || (process.platform === 'win32' ? path.join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'tar.exe') : 'tar');
    return new Promise((resolve, reject) => {
      const child = execFile(tar, ['-xf', zip, '-C', destination], { windowsHide: true, maxBuffer: 1 << 20 }, error => error ? reject(new Error('No se pudo descomprimir: ' + error.message)) : resolve());
      signal.addEventListener('abort', () => child.kill(), { once: true });
    });
  }

  async function installOne(item, release, controller, progress) {
    const temporary = path.join(root, `.component-${item.id}.download`);
    const zip = temporary + '.zip';
    const extracted = path.join(temporary, 'files');
    try {
      await fsp.rm(temporary, { recursive: true, force: true }); await fsp.rm(zip, { force: true });
      await fsp.mkdir(extracted, { recursive: true });
      const total = crypto.createHash('sha256');
      const out = fs.createWriteStream(zip);
      let received = 0;
      try {
        for (const part of item.parts) {
          const response = await http(checkUrl(part.url), { signal: controller.signal, headers: { 'User-Agent': 'VS-Voxi' } });
          if (!response.ok || !response.body) throw new Error(`La descarga respondió ${response.status}`);
          const hash = crypto.createHash('sha256'); let got = 0;
          const reader = response.body.getReader();
          for (;;) {
            const { done, value } = await reader.read(); if (done) break;
            got += value.length; if (got > part.size) throw new Error('La descarga supera el tamaño publicado');
            hash.update(value); total.update(value); received += value.length;
            if (!out.write(value)) await new Promise(resolve => out.once('drain', resolve));
            progress({ id: item.id, phase: 'download', received, total: item.size });
          }
          if (got !== part.size) throw new Error('Descarga incompleta de ' + part.name);
          if (hash.digest('hex') !== part.sha256) throw new Error('La comprobación SHA-256 de ' + part.name + ' no coincide; se ha descartado');
        }
      } finally { await new Promise(resolve => out.end(resolve)); }
      if (total.digest('hex') !== item.sha256) throw new Error('La comprobación SHA-256 de ' + item.title + ' no coincide; se ha descartado');
      progress({ id: item.id, phase: 'extract' });
      await extract(zip, extracted, controller.signal);
      if (controller.signal.aborted) throw new Error('Instalación cancelada');
      await fsp.rm(zip, { force: true });
      for (const relative of item.paths) if (!fs.existsSync(path.join(extracted, ...relative.split('/')))) throw new Error(`El paquete de ${item.title} no contiene ${relative}`);
      progress({ id: item.id, phase: 'activate' });
      await beforeReplace(item.id);
      const moved = [];
      try {
        for (const relative of item.paths) {
          const target = abs(relative), old = target + '.old';
          await fsp.mkdir(path.dirname(target), { recursive: true });
          await fsp.rm(old, { recursive: true, force: true });
          if (fs.existsSync(target)) await fsp.rename(target, old);
          await fsp.rename(path.join(extracted, ...relative.split('/')), target);
          moved.push(relative);
        }
      } catch (error) {
        for (const relative of moved.reverse()) { const target = abs(relative); await fsp.rm(target, { recursive: true, force: true }); if (fs.existsSync(target + '.old')) await fsp.rename(target + '.old', target); }
        throw error;
      }
      for (const relative of item.paths) await fsp.rm(abs(relative) + '.old', { recursive: true, force: true });
      await fsp.mkdir(markers, { recursive: true });
      await fsp.writeFile(path.join(markers, item.id + '.json'), JSON.stringify({ id: item.id, version: item.version, tag: release.tag, paths: item.paths, installedAt: new Date().toISOString() }, null, 2));
      if (layout.engineInstalled) repairVenvHomes(layout.sourceRoot);
      progress({ id: item.id, phase: 'done' });
    } finally {
      await fsp.rm(temporary, { recursive: true, force: true }).catch(() => {});
      await fsp.rm(zip, { force: true }).catch(() => {});
    }
  }

  async function install(ids, progress = () => {}) {
    if (job) throw new Error('Ya hay una instalación en curso');
    ids = [...new Set((Array.isArray(ids) ? ids : [ids]).filter(id => CATALOG.some(entry => entry.id === id)))];
    if (!ids.length) throw new Error('No se ha elegido ningún componente');
    const controller = new AbortController();
    job = { ids, current: null, controller };
    const results = [];
    try {
      progress({ phase: 'check' });
      const release = await check(controller.signal);
      if (!release.available) throw new Error(release.reason);
      if (!release.compatible) throw new Error(`Estos componentes necesitan VS Voxi ${release.minAppVersion} o superior`);
      const items = ids.map(id => release.components.find(item => item.id === id) || { id, missing: true });
      const needed = items.filter(item => !item.missing).reduce((sum, item) => sum + item.size * 2.2, 0);
      if (await freeSpace() < needed) throw new Error('No hay espacio suficiente: se necesitan unos ' + Math.ceil(needed / 1e8) / 10 + ' GB libres');
      for (const item of items) {
        if (controller.signal.aborted) throw new Error('Instalación cancelada');
        if (item.missing) { results.push({ id: item.id, ok: false, error: 'No está publicado en esta versión de componentes' }); continue; }
        job.current = item.id;
        try { await installOne(item, release, controller, progress); results.push({ id: item.id, ok: true, version: item.version }); }
        catch (error) {
          if (controller.signal.aborted) throw new Error('Instalación cancelada');
          results.push({ id: item.id, ok: false, error: error.message });
          progress({ id: item.id, phase: 'error', error: error.message });
        }
      }
      return { results, status: status() };
    } finally { job = null; }
  }

  function cancel() { job?.controller.abort(); }

  async function uninstall(id, { beforeRemove = async () => {} } = {}) {
    if (job) throw new Error('Hay una instalación en curso');
    const info = marker(id);
    const entry = CATALOG.find(item => item.id === id);
    if (!entry) throw new Error('Componente desconocido');
    if (!info) throw new Error(`${entry.title} no se instaló desde VS Voxi: bórralo a mano o reinstálalo desde aquí para poder gestionarlo.`);
    const paths = (info.paths || []).map(safeRelative).filter(Boolean);
    await beforeRemove(id);
    for (const relative of paths) await fsp.rm(abs(relative), { recursive: true, force: true });
    await fsp.rm(path.join(markers, id + '.json'), { force: true });
    return status();
  }

  return { status, check, install, cancel, uninstall };
}

module.exports = { CATALOG, REPOSITORY, TAG_PREFIX, MANIFEST, ALLOWED_PREFIXES, createComponentService, validateManifest, safeRelative, compareVersions };
