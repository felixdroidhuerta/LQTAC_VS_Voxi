'use strict';
// Puente JSON-lines con backend/voice_bridge.py. Lo comparten la ventana, el servidor MCP y Voxi
// (antes había dos copias del mismo código y dos procesos Python cuando la app y el MCP convivían).
// El proceso Python atiende varias peticiones a la vez, así que una clonación larga ya no bloquea
// el análisis de onda ni la lista de proyectos.
const fs = require('node:fs');
const { spawn } = require('node:child_process');
const { pythonExecutable } = require('./paths.cjs');

class PythonBridge {
  constructor(layout, { log = (...args) => console.warn('[python-bridge]', ...args), spawnImpl = spawn } = {}) {
    this.layout = layout;
    this.log = log;
    this.spawnImpl = spawnImpl;
    this.child = null;
    this.nextId = 1;
    this.pending = new Map();
    this.buffer = '';
  }

  environment() {
    const { layout } = this;
    const env = {
      ...process.env,
      LQTAC_SOURCE_ROOT: layout.sourceRoot,
      LQTAC_VOICE_OUTPUT_ROOT: layout.outputRoot,
      LQTAC_STT_ROOT: layout.sttRoot,
      PYTHONUTF8: '1',
      PYTHONDONTWRITEBYTECODE: '1'
    };
    delete env.ELECTRON_RUN_AS_NODE;
    if (layout.hfHome) {
      env.HF_HOME = layout.hfHome;
      env.HF_HUB_CACHE = require('node:path').join(layout.hfHome, 'hub');
    }
    return env;
  }

  start() {
    if (this.child) return;
    for (const directory of [this.layout.outputRoot, this.layout.sttRoot]) {
      try { fs.mkdirSync(directory, { recursive: true }); } catch (error) { this.log(`No se pudo crear ${directory}: ${error.message}`); }
    }
    const child = this.spawnImpl(pythonExecutable(this.layout.sourceRoot), ['-u', this.layout.bridgeScript], {
      cwd: this.layout.sourceRoot,
      env: this.environment(),
      stdio: ['pipe', 'pipe', 'pipe'],
      windowsHide: true
    });
    this.child = child;
    child.stdout.setEncoding('utf8');
    child.stdout.on('data', chunk => this.consume(chunk));
    child.stderr.setEncoding('utf8');
    child.stderr.on('data', chunk => this.log(chunk.trim()));
    child.stdin.on('error', error => this.failPending(error));
    child.on('error', error => { this.failPending(error); if (this.child === child) this.child = null; });
    child.on('close', code => {
      if (this.child === child) this.child = null;
      this.failPending(new Error(`El motor de voz terminó con código ${code ?? 'desconocido'}.`));
    });
  }

  consume(chunk) {
    this.buffer += chunk;
    const lines = this.buffer.split(/\r?\n/);
    this.buffer = lines.pop() || '';
    for (const line of lines) {
      if (!line.trim()) continue;
      let message;
      try { message = JSON.parse(line); } catch (error) { this.log('Respuesta no válida: ' + error.message); continue; }
      const pending = this.pending.get(message.id);
      if (!pending) continue;
      this.pending.delete(message.id);
      if (message.ok === false) pending.reject(new Error(message.error || 'Error del motor de voz.'));
      else pending.resolve(message.result);
    }
  }

  request(op, payload = {}) {
    try { this.start(); } catch (error) { return Promise.reject(error); }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.child.stdin.write(`${JSON.stringify({ ...payload, id, op })}\n`);
    });
  }

  failPending(error) {
    for (const { reject } of this.pending.values()) reject(error);
    this.pending.clear();
  }

  stop() {
    const child = this.child;
    if (!child) return;
    this.child = null;
    try { child.stdin.end(); } catch (_) {}
    child.kill();
  }
}

module.exports = { PythonBridge };
