#!/usr/bin/env node
'use strict';
// Servidor MCP stdio de Voice Studio para Claude, Codex u otros clientes.
// La app no necesita estar abierta: este proceso arranca su propio motor Python cuando hace falta.
const fs = require('node:fs');
const path = require('node:path');
const { resolveLayout } = require('../core/paths.cjs');
const { PythonBridge } = require('../core/python-bridge.cjs');
const { createVoiceStudioTools } = require('./tools.cjs');

const APP_ROOT = path.resolve(__dirname, '..');
const APP_VERSION = (() => { try { return JSON.parse(fs.readFileSync(path.join(APP_ROOT, 'package.json'), 'utf8')).version || '0.0.0'; } catch (_) { return '0.0.0'; } })();
const layout = resolveLayout({ appRoot: APP_ROOT });
const bridge = new PythonBridge(layout, { log: message => process.stderr.write('[VS Voxi] ' + message + '\n') });
const voice = createVoiceStudioTools({ bridge, layout });

const prompts = [{ name: 'crear_narracion_para_cinema', description: 'Planifica y genera una narración coordinada con Cinema Studio.', arguments: [{ name: 'objetivo', required: true }, { name: 'idioma', required: false }, { name: 'estilo', required: false }] }];
function promptMessages(args) {
  return [{ role: 'user', content: { type: 'text', text: `Objetivo: ${args.objetivo}\nIdioma preferido: ${args.idioma || 'preguntar si no se deduce'}\nEstilo: ${args.estilo || 'preguntar'}\n\nLee primero voice-studio://manual/cinema-studio-integration. Consulta voice_catalog antes de proponer voces. Si hay varias opciones creativamente distintas, genera pruebas y pide al usuario que elija. Lee el proyecto de Cinema Studio antes de editar, guarda una copia LQTS y coloca las narraciones en una pista Narración respetando posiciones y escenas.` } }];
}
function content(value) {
  return { content: [{ type: 'text', text: typeof value === 'string' ? value : JSON.stringify(value, null, 2) }], structuredContent: value && typeof value === 'object' && !Array.isArray(value) ? value : undefined };
}

async function handle(message) {
  const method = message.method;
  if (method === 'initialize') return { protocolVersion: message.params?.protocolVersion || '2025-06-18', capabilities: { tools: { listChanged: false }, resources: { subscribe: false, listChanged: false }, prompts: { listChanged: false } }, serverInfo: { name: 'voice-studio-mcp', version: APP_VERSION, title: 'VS Voxi · Voice Studio by LQTAC' }, instructions: 'Consulta voice_catalog antes de generar. Usa los manuales MCP para coordinar narraciones con Cinema Studio.' };
  if (method === 'ping') return {};
  if (method === 'tools/list') return { tools: voice.tools };
  if (method === 'tools/call') {
    try { return content(await voice.call(message.params?.name, message.params?.arguments || {})); }
    catch (error) { return { content: [{ type: 'text', text: error.message }], isError: true }; }
  }
  if (method === 'resources/list') return { resources: voice.resources };
  if (method === 'resources/read') return { contents: [{ uri: message.params.uri, mimeType: message.params.uri.endsWith('capabilities') ? 'application/json' : 'text/markdown', text: await voice.readResource(message.params.uri) }] };
  if (method === 'prompts/list') return { prompts };
  if (method === 'prompts/get') { if (message.params?.name !== prompts[0].name) throw new Error('Prompt no encontrado.'); return { description: prompts[0].description, messages: promptMessages(message.params.arguments || {}) }; }
  if (method?.startsWith('notifications/')) return null;
  throw Object.assign(new Error(`Método no soportado: ${method}`), { code: -32601 });
}

let input = '';
process.stdin.setEncoding('utf8');
process.stdin.on('data', chunk => {
  input += chunk;
  for (;;) {
    const index = input.indexOf('\n'); if (index < 0) break;
    const line = input.slice(0, index).trim(); input = input.slice(index + 1);
    if (!line) continue;
    let message;
    try { message = JSON.parse(line); } catch (_) { continue; }
    Promise.resolve().then(() => handle(message)).then(result => {
      if (message.id === undefined || result === null) return;
      process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: message.id, result }) + '\n');
    }).catch(error => {
      if (message.id === undefined) return;
      process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: message.id, error: { code: error.code || -32000, message: error.message } }) + '\n');
    });
  }
});
process.stdin.on('end', () => setTimeout(() => { bridge.stop(); process.exit(0); }, 5000).unref());
process.on('SIGINT', () => { bridge.stop(); process.exit(0); });
process.on('SIGTERM', () => { bridge.stop(); process.exit(0); });
