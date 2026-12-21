'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { execFileSync } = require('node:child_process');
const { createComponentService, validateManifest, safeRelative } = require('../core/components.cjs');
const { resolveLayout } = require('../core/paths.cjs');
const { tempDir } = require('./helpers.cjs');

const sha = buffer => crypto.createHash('sha256').update(buffer).digest('hex');

// Publica en un «GitHub» falso un paquete con voxi/voxi.json y voxi/models/m.gguf, partido en dos.
function fakeRelease({ corruptPart = false, paths = ['voxi'], extraManifest = {} } = {}) {
  const stage = tempDir('stage-');
  fs.mkdirSync(path.join(stage, 'voxi', 'models'), { recursive: true });
  fs.writeFileSync(path.join(stage, 'voxi', 'voxi.json'), JSON.stringify({ version: '1.0.0', runtime: 'runtime/llama-server.exe', model: 'models/m.gguf' }));
  fs.writeFileSync(path.join(stage, 'voxi', 'models', 'm.gguf'), crypto.randomBytes(5000));
  const archive = path.join(tempDir('pkg-'), 'voxi.tar');
  execFileSync('tar', ['-cf', archive, '-C', stage, 'voxi']);
  const data = fs.readFileSync(archive);
  const parts = [data.subarray(0, 4000), data.subarray(4000)];
  const assets = {};
  const manifest = { schema: 'vs-voxi.components.v1', minAppVersion: '1.0.0', components: [{ id: 'voxi', version: '1.0.0', size: data.length, sha256: sha(data), paths, parts: parts.map((part, i) => ({ name: `voxi-1.0.0.zip.00${i + 1}`, size: part.length, sha256: sha(part) })) }], ...extraManifest };
  parts.forEach((part, i) => { assets[`voxi-1.0.0.zip.00${i + 1}`] = corruptPart && i === 1 ? Buffer.from(part).fill(1) : part; });
  assets['components.json'] = Buffer.from(JSON.stringify(manifest));
  const base = 'https://github.com/felixdroidhuerta/LQTAC_VS_Voxi/releases/download/components-v1.0.0/';
  const release = [{ tag_name: 'components-v1.0.0', draft: false, prerelease: false, assets: Object.entries(assets).map(([name, buffer]) => ({ name, size: buffer.length, browser_download_url: base + name })) }];
  const http = async url => {
    if (url.startsWith('https://api.github.com/')) return new Response(JSON.stringify(release), { status: 200 });
    const name = url.slice(base.length);
    if (!assets[name]) return new Response('no', { status: 404 });
    return new Response(assets[name], { status: 200 });
  };
  return { http, manifest };
}

function installedLayout() {
  const root = tempDir('install-');
  fs.mkdirSync(path.join(root, 'resources', 'app'), { recursive: true });
  return resolveLayout({ appRoot: path.join(root, 'resources', 'app'), env: {} });
}

test('instala, marca y desinstala un componente verificado por SHA-256', async () => {
  const layout = installedLayout();
  const { http } = fakeRelease();
  const stopped = [];
  const service = createComponentService({ layout, appVersion: '1.0.0', http, tarCommand: 'tar', beforeReplace: async id => stopped.push(id) });
  assert.equal(service.status().components.find(c => c.id === 'voxi').installed, false);
  const phases = [];
  const result = await service.install(['voxi'], event => phases.push(event.phase));
  assert.deepEqual(result.results, [{ id: 'voxi', ok: true, version: '1.0.0' }]);
  assert.ok(phases.includes('download') && phases.includes('done'));
  assert.deepEqual(stopped, ['voxi']);
  assert.ok(fs.existsSync(path.join(layout.installRoot, 'voxi', 'models', 'm.gguf')));
  const entry = service.status().components.find(c => c.id === 'voxi');
  assert.equal(entry.installed, true); assert.equal(entry.version, '1.0.0');
  assert.equal(fs.readdirSync(layout.installRoot).filter(name => name.includes('.download')).length, 0, 'no quedan temporales');
  await service.uninstall('voxi');
  assert.equal(fs.existsSync(path.join(layout.installRoot, 'voxi')), false);
  assert.equal(service.status().components.find(c => c.id === 'voxi').installed, false);
});

test('una parte alterada se descarta y no toca lo instalado', async () => {
  const layout = installedLayout();
  fs.mkdirSync(path.join(layout.installRoot, 'voxi'), { recursive: true });
  fs.writeFileSync(path.join(layout.installRoot, 'voxi', 'voxi.json'), 'anterior');
  const service = createComponentService({ layout, appVersion: '1.0.0', http: fakeRelease({ corruptPart: true }).http, tarCommand: 'tar' });
  const result = await service.install(['voxi']);
  assert.equal(result.results[0].ok, false);
  assert.match(result.results[0].error, /SHA-256/);
  assert.equal(fs.readFileSync(path.join(layout.installRoot, 'voxi', 'voxi.json'), 'utf8'), 'anterior');
});

test('el paquete tiene que contener todas las rutas que anuncia', async () => {
  const layout = installedLayout();
  const service = createComponentService({ layout, appVersion: '1.0.0', http: fakeRelease({ paths: ['voxi', 'data/stt/bin'] }).http, tarCommand: 'tar' });
  const result = await service.install(['voxi']);
  assert.match(result.results[0].error, /no contiene data\/stt\/bin/);
});

test('una versión de la app demasiado antigua no instala nada', async () => {
  const layout = installedLayout();
  const service = createComponentService({ layout, appVersion: '0.9.0', http: fakeRelease().http, tarCommand: 'tar' });
  await assert.rejects(service.install(['voxi']), /necesitan VS Voxi 1\.0\.0/);
});

test('el manifiesto no puede escribir fuera de las carpetas de componentes', () => {
  for (const bad of ['../fuera', 'data/projects', 'resources/app', 'C:/Windows', '/etc', 'voxi/../../x', 'engine/config/voice_profiles.json']) assert.equal(safeRelative(bad), null, bad);
  for (const good of ['voxi', 'data/stt/bin', 'engine/runtime/.venv_qwen', 'engine/runtime/hf_cache/hub/models--Qwen--x', 'engine/tools/python/Python312']) assert.equal(safeRelative(good), good, good);
  const base = { schema: 'vs-voxi.components.v1', components: [{ id: 'voxi', version: '1', size: 10, sha256: 'a'.repeat(64), paths: ['voxi'], parts: [{ name: 'p1', size: 10, sha256: 'b'.repeat(64) }] }] };
  assert.equal(validateManifest(base).length, 1);
  assert.throws(() => validateManifest({ ...base, components: [{ ...base.components[0], id: 'virus' }] }), /desconocido/);
  assert.throws(() => validateManifest({ ...base, components: [{ ...base.components[0], paths: ['../x'] }] }), /Rutas/);
  assert.throws(() => validateManifest({ ...base, components: [{ ...base.components[0], size: 11 }] }), /no coincide/);
  assert.throws(() => validateManifest({ ...base, components: [{ ...base.components[0], parts: [{ name: '../p', size: 10, sha256: 'b'.repeat(64) }] }] }), /Partes/);
});

test('solo descarga de GitHub', async () => {
  const layout = installedLayout();
  const http = async () => new Response(JSON.stringify([{ tag_name: 'components-v1.0.0', draft: false, prerelease: false, assets: [{ name: 'components.json', size: 1, browser_download_url: 'https://ejemplo.com/components.json' }] }]));
  const service = createComponentService({ layout, appVersion: '1.0.0', http });
  await assert.rejects(service.check(), /no permitido/);
});
