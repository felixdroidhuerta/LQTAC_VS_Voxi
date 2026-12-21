'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { resolveLayout, repairVenvHomes, installRootFor } = require('../core/paths.cjs');
const { tempDir } = require('./helpers.cjs');

test('la app instalada usa engine/, data/ y voxi/ junto al ejecutable', () => {
  const root = tempDir();
  const appRoot = path.join(root, 'resources', 'app');
  fs.mkdirSync(appRoot, { recursive: true });
  fs.mkdirSync(path.join(root, 'engine'), { recursive: true });
  const layout = resolveLayout({ appRoot, env: {} });
  assert.equal(layout.installRoot, root);
  assert.equal(layout.sourceRoot, path.join(root, 'engine'));
  assert.equal(layout.engineInstalled, true);
  assert.equal(layout.projectsRoot, path.join(root, 'data', 'projects'));
  assert.equal(layout.voxiRoot, path.join(root, 'voxi'));
  assert.equal(layout.hfHome, path.join(root, 'engine', 'runtime', 'hf_cache'));
});

test('en desarrollo se usa ../LQTAC_VS y la caché de modelos del usuario', () => {
  const parent = tempDir();
  const repo = path.join(parent, 'VS_Voxi');
  fs.mkdirSync(repo); fs.mkdirSync(path.join(parent, 'LQTAC_VS'));
  const layout = resolveLayout({ appRoot: repo, env: {} });
  assert.equal(installRootFor(repo), repo);
  assert.equal(layout.sourceRoot, path.join(parent, 'LQTAC_VS'));
  assert.equal(layout.engineInstalled, false);
  assert.equal(layout.hfHome, null);
  assert.equal(layout.dataRoot, path.join(repo, 'data'));
});

test('el portable antiguo (resources/LQTAC_VS) sigue funcionando', () => {
  const root = tempDir();
  const appRoot = path.join(root, 'resources', 'app');
  fs.mkdirSync(appRoot, { recursive: true }); fs.mkdirSync(path.join(root, 'resources', 'LQTAC_VS'));
  assert.equal(resolveLayout({ appRoot, env: {} }).sourceRoot, path.join(root, 'resources', 'LQTAC_VS'));
});

test('repairVenvHomes apunta cada venv al Python del propio motor', () => {
  const engine = tempDir();
  for (const version of ['311', '312']) {
    fs.mkdirSync(path.join(engine, 'tools', 'python', 'Python' + version), { recursive: true });
    fs.writeFileSync(path.join(engine, 'tools', 'python', 'Python' + version, 'python.exe'), '');
  }
  const venv = path.join(engine, 'runtime', '.venv_qwen');
  fs.mkdirSync(venv, { recursive: true });
  fs.writeFileSync(path.join(venv, 'pyvenv.cfg'), 'home = C:\\Users\\otro\\LQTAC_VS\\tools\\python\\Python312\ninclude-system-site-packages = false\nversion = 3.12.10\nexecutable = C:\\Users\\otro\\LQTAC_VS\\tools\\python\\Python312\\python.exe\n');
  assert.deepEqual(repairVenvHomes(engine), ['.venv_qwen']);
  const cfg = fs.readFileSync(path.join(venv, 'pyvenv.cfg'), 'utf8');
  assert.match(cfg, new RegExp('home = ' + path.join(engine, 'tools', 'python', 'Python312').replace(/[\\^$.*+?()[\]{}|]/g, '\\$&')));
  assert.match(cfg, /version = 3\.12\.10/);
  assert.deepEqual(repairVenvHomes(engine), [], 'la segunda vez no cambia nada');
});
