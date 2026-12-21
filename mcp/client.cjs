'use strict';
// Cliente MCP stdio mínimo para que Voxi use servidores externos (por ejemplo, el MCP de Cinema Studio).
// Se configuran en data/voxi/mcp-servers.json con el mismo formato que Claude:
//   { "mcpServers": { "cinema-studio": { "command": "…", "args": ["…"], "env": { … } } } }
const { spawn } = require('node:child_process');

const PROTOCOL = '2025-06-18';

class McpStdioClient {
  constructor(name, config, { spawnImpl = spawn, initTimeout = 20000, callTimeout = 600000 } = {}) {
    if (!config || typeof config.command !== 'string' || !config.command.trim()) throw new Error(`El servidor MCP «${name}» no tiene command.`);
    this.name = name;
    this.config = config;
    this.spawnImpl = spawnImpl;
    this.initTimeout = initTimeout;
    this.callTimeout = callTimeout;
    this.child = null;
    this.pending = new Map();
    this.nextId = 1;
    this.buffer = '';
    this.stderr = '';
    this.info = null;
  }

  async connect() {
    if (this.child) return this;
    const env = { ...process.env, ...(this.config.env || {}) };
    this.child = this.spawnImpl(this.config.command, Array.isArray(this.config.args) ? this.config.args.map(String) : [], { cwd: this.config.cwd || undefined, env, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
    this.child.stdout.setEncoding('utf8');
    this.child.stdout.on('data', chunk => this.consume(chunk));
    this.child.stderr.setEncoding('utf8');
    this.child.stderr.on('data', chunk => { this.stderr = (this.stderr + chunk).slice(-2000); });
    this.child.stdin.on('error', () => {});
    const failAll = error => { for (const { reject, timer } of this.pending.values()) { clearTimeout(timer); reject(error); } this.pending.clear(); };
    this.child.on('error', error => { failAll(new Error(`No se pudo arrancar «${this.name}»: ${error.message}`)); this.child = null; });
    this.child.on('close', code => { failAll(new Error(`El servidor MCP «${this.name}» se cerró (código ${code})` + (this.stderr ? ': ' + this.stderr.trim().split('\n').slice(-2).join(' ') : ''))); this.child = null; });
    const result = await this.request('initialize', { protocolVersion: PROTOCOL, capabilities: {}, clientInfo: { name: 'voxi', version: '1.0.0' } }, this.initTimeout);
    this.info = result;
    this.notify('notifications/initialized');
    return this;
  }

  consume(chunk) {
    this.buffer += chunk;
    for (;;) {
      const index = this.buffer.indexOf('\n'); if (index < 0) break;
      const line = this.buffer.slice(0, index).trim(); this.buffer = this.buffer.slice(index + 1);
      if (!line) continue;
      let message; try { message = JSON.parse(line); } catch (_) { continue; }
      if (message.id === undefined || !this.pending.has(message.id)) continue;
      const { resolve, reject, timer } = this.pending.get(message.id);
      clearTimeout(timer); this.pending.delete(message.id);
      if (message.error) reject(new Error(message.error.message || 'Error del servidor MCP')); else resolve(message.result);
    }
  }

  request(method, params, timeout = this.callTimeout) {
    if (!this.child) return Promise.reject(new Error(`El servidor MCP «${this.name}» no está conectado.`));
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { this.pending.delete(id); reject(new Error(`«${this.name}» no respondió a ${method} a tiempo.`)); }, timeout);
      this.pending.set(id, { resolve, reject, timer });
      this.child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
    });
  }
  notify(method, params) { if (this.child) this.child.stdin.write(JSON.stringify({ jsonrpc: '2.0', method, ...(params ? { params } : {}) }) + '\n'); }

  async listTools() {
    const tools = []; let cursor;
    for (let page = 0; page < 10; page++) {
      const result = await this.request('tools/list', cursor ? { cursor } : {}, this.initTimeout);
      tools.push(...(result?.tools || []));
      cursor = result?.nextCursor; if (!cursor) break;
    }
    return tools;
  }

  async callTool(name, args) {
    const result = await this.request('tools/call', { name, arguments: args || {} });
    const text = (result?.content || []).filter(item => item.type === 'text').map(item => item.text).join('\n');
    if (result?.isError) throw new Error(text || 'La herramienta devolvió un error.');
    return result?.structuredContent ?? (text || result);
  }

  close() { const child = this.child; this.child = null; if (child) { try { child.stdin.end(); } catch (_) {} child.kill(); } }
}

module.exports = { McpStdioClient };
