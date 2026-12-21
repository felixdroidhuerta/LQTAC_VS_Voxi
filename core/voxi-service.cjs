'use strict';
// Voxi: asistente de VS Voxi con un modelo pequeño local (llama.cpp + Qwen3, igual que Qbit en Cinema Studio).
// Habla por escrito y usa herramientas MCP: las de Voice Studio (en el mismo proceso, con el puente Python de la app)
// y las de los servidores MCP externos que el usuario añada en data/voxi/mcp-servers.json.
//
// Seguridad: el modelo solo propone llamadas. Las de lectura se ejecutan solas; cualquier herramienta que cree,
// cambie o borre algo espera a que el usuario pulse «Hacer» en el panel. Borrar proyectos no está disponible para Voxi.
//
// Carpeta del módulo (componente «voxi»): <raíz>/voxi
//   voxi.json   {version, engine, runtime:'runtime/llama-server.exe', model:'models/….gguf', context?}
//   runtime/    llama-server y sus DLL
//   models/     modelo GGUF
const fs = require('node:fs');
const path = require('node:path');
const net = require('node:net');
const os = require('node:os');
const crypto = require('node:crypto');
const { spawn } = require('node:child_process');
const { McpStdioClient } = require('../mcp/client.cjs');

const NO_THINKING = { chat_template_kwargs: { enable_thinking: false } };
const MAX_ROUNDS = 6;
const RESULT_LIMIT = 1800;
// Voxi no ve estas herramientas: borrar es cosa del usuario y los perfiles necesitan una transcripción exacta.
const HIDDEN_TOOLS = new Set(['voice_project_delete', 'voice_save_clone_profile', 'voice_project_save']);
// Campos de generación que un modelo pequeño no necesita (Cinema Studio, ajustes finos de cada motor).
const TRIMMED_FIELDS = new Set(['cinema_project', 'scene_id', 'track_name', 'position_seconds', 'target_duration', 'output_directory', 'model', 'temperature', 'length_scale', 'speed', 'accent', 'executable']);
const AUDIO_FILE = /\.(mp3|wav|flac|ogg|m4a|aac|ulaw|alaw|sln|sln16)$/i;

const SYSTEM_PROMPT = `Eres Voxi, el asistente de VS Voxi (Voice Studio by LQTAC): un pajarito robot con cascos, amable y breve.
Hablas en español salvo que te escriban en otro idioma. Respondes en una a tres frases cortas, sin listas largas.
Ayudas con todo lo de VS Voxi: generar voces (Edge, Azure, Qwen, MeloTTS, Matxa), clonar voces con perfiles, transcribir (STT), editar, convertir, fusionar y dividir audio, y los proyectos .tacvs.
Reglas:
- Usa las herramientas para datos reales. No inventes voces, rutas de archivo ni resultados.
- Antes de elegir una voz que no conoces, consulta voice_catalog (con locale, p. ej. "es-ES").
- Si no te dicen motor ni voz, usa engine "edge" y voice "es-ES-ElviraNeural".
- "Este audio" o "el audio activo" es la ruta que aparece en CONTEXTO.
- Las herramientas que crean archivos piden permiso al usuario: llámalas directamente, la app se lo pregunta.
- Si te piden algo ajeno a VS Voxi, dilo con amabilidad en una frase.
- Para lo que hace el usuario a mano (botones, menús), explícalo sin herramientas: Generación de voz, Clonador de voz, STT / Transcripción, Proyectos, Editor de audio (FX, Fusión, Conversión, IDTAG) y Configuración (Componentes, MCP).`;

function createVoxiService({ layout, voiceTools, appVersion = '0.0.0', fetchImpl = fetch, spawnImpl = spawn, threads = Math.max(2, Math.min(8, (os.availableParallelism?.() || 4) - 1)), pathToUrl = p => require('node:url').pathToFileURL(p).href }) {
  const directory = layout.voxiRoot;
  const settingsFile = path.join(layout.voxiDataRoot, 'settings.json');
  const serversFile = path.join(layout.voxiDataRoot, 'mcp-servers.json');
  let child = null, port = 0, state = 'stopped', lastError = '', starting = null, log = '';
  let messages = [], paused = null, busy = false, toolsCache = null;
  const external = new Map();
  const allowSession = new Set();
  process.once('exit', () => { if (child) child.kill(); for (const client of external.values()) client.close(); });

  // ---------- Motor local -------------------------------------------------------------------------------------
  function readManifest(folder = directory) {
    try {
      const info = JSON.parse(fs.readFileSync(path.join(folder, 'voxi.json'), 'utf8').replace(/^\uFEFF/, ''));
      const inside = value => { if (typeof value !== 'string' || !value || path.isAbsolute(value) || value.split(/[\\/]/).includes('..')) return null; const file = path.join(folder, value); return fs.existsSync(file) ? file : null; };
      const runtime = inside(info.runtime), model = inside(info.model);
      return { info, runtime, model, ok: !!(runtime && model) };
    } catch (_) { return null; }
  }
  function status() {
    const manifest = readManifest();
    return { installed: !!manifest?.ok, broken: !!manifest && !manifest.ok, version: manifest?.info.version || null, engine: manifest?.info.engine || null, state, error: lastError, busy, paused: paused ? publicPending() : null, settings: readSettings(), path: directory };
  }
  const freePort = () => new Promise((resolve, reject) => { const server = net.createServer(); server.once('error', reject); server.listen(0, '127.0.0.1', () => { const p = server.address().port; server.close(() => resolve(p)); }); });
  const pidFile = path.join(os.tmpdir(), 'vs-voxi-llama-' + crypto.createHash('sha1').update(directory.toLowerCase()).digest('hex').slice(0, 12) + '.pid');
  async function killOrphan() {
    let pid; try { pid = Number(fs.readFileSync(pidFile, 'utf8')); } catch (_) { return; }
    if (!(pid > 0) || pid === child?.pid) return;
    if (process.platform === 'win32') {
      const out = await new Promise(resolve => require('node:child_process').execFile('tasklist', ['/FI', 'PID eq ' + pid, '/FO', 'CSV', '/NH'], { windowsHide: true }, (error, stdout) => resolve(error ? '' : stdout)));
      if (!/^"llama-server\.exe"/i.test(out.trim())) return;
    }
    try { process.kill(pid); } catch (_) {}
  }
  async function waitHealthy(timeout) {
    const until = Date.now() + timeout;
    while (Date.now() < until) {
      if (!child) throw new Error('El motor de Voxi se cerró al arrancar' + (log ? ': ' + log.trim().split('\n').slice(-2).join(' ') : ''));
      try { const response = await fetchImpl(`http://127.0.0.1:${port}/health`); if (response.ok && (await response.json()).status === 'ok') return; } catch (_) {}
      await new Promise(resolve => setTimeout(resolve, 400));
    }
    throw new Error('El motor de Voxi no respondió a tiempo');
  }
  async function start() {
    if (state === 'ready') return status();
    if (starting) return starting;
    starting = (async () => {
      const manifest = readManifest();
      if (!manifest?.ok) throw new Error('La IA de Voxi no está instalada. Instálala en Configuración → Componentes.');
      state = 'starting'; lastError = ''; log = ''; port = await freePort();
      await killOrphan();
      const context = String(Math.max(4096, Math.min(32768, Number(manifest.info.context) || 8192)));
      child = spawnImpl(manifest.runtime, ['-m', manifest.model, '--host', '127.0.0.1', '--port', String(port), '-c', context, '-np', '1', '-t', String(threads), '--jinja', '--no-webui'], { cwd: path.dirname(manifest.runtime), windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
      try { fs.writeFileSync(pidFile, String(child.pid)); } catch (_) {}
      const keep = data => { log = (log + data).slice(-4000); };
      child.stdout?.on('data', keep); child.stderr?.on('data', keep);
      child.once('exit', () => { child = null; if (state !== 'stopped') { state = 'stopped'; lastError = lastError || 'El motor de Voxi se ha detenido'; } });
      try { await waitHealthy(120000); state = 'ready'; }
      catch (error) { stop(); lastError = error.message; throw error; }
      finally { starting = null; }
      return status();
    })();
    return starting;
  }
  function stop() { state = 'stopped'; if (child) { child.kill(); child = null; } }
  async function stopAndWait() {
    const current = child; stop();
    if (current && current.exitCode === null && current.signalCode === null) await new Promise(resolve => { current.once('exit', resolve); setTimeout(resolve, 10000); });
  }

  // ---------- Ajustes y servidores MCP externos ---------------------------------------------------------------
  function readSettings() {
    try { return { speak: false, voice: 'es-ES-ElviraNeural', ...JSON.parse(fs.readFileSync(settingsFile, 'utf8')) }; }
    catch (_) { return { speak: false, voice: 'es-ES-ElviraNeural' }; }
  }
  function saveSettings(patch = {}) {
    const next = { ...readSettings() };
    if (typeof patch.speak === 'boolean') next.speak = patch.speak;
    if (typeof patch.voice === 'string' && /^[A-Za-z]{2,3}-[A-Za-z]{2,4}-[A-Za-z0-9-]+$/.test(patch.voice)) next.voice = patch.voice;
    fs.mkdirSync(layout.voxiDataRoot, { recursive: true });
    fs.writeFileSync(settingsFile, JSON.stringify(next, null, 2));
    return next;
  }
  function readServers() {
    try { const data = JSON.parse(fs.readFileSync(serversFile, 'utf8')); return data?.mcpServers && typeof data.mcpServers === 'object' ? data : { mcpServers: {} }; }
    catch (_) { return { mcpServers: {} }; }
  }
  function serversText() { return JSON.stringify(readServers(), null, 2); }
  function saveServers(text) {
    let data;
    try { data = JSON.parse(String(text || '{}')); } catch (error) { throw new Error('El JSON no es válido: ' + error.message); }
    if (!data || typeof data !== 'object' || typeof data.mcpServers !== 'object' || Array.isArray(data.mcpServers)) throw new Error('Falta el objeto "mcpServers".');
    for (const [name, config] of Object.entries(data.mcpServers)) {
      if (!/^[A-Za-z0-9_-]{1,40}$/.test(name)) throw new Error(`Nombre de servidor no válido: ${name}`);
      if (name === 'vs-voxi' || name === 'voice-studio') throw new Error('Voice Studio ya está conectado a Voxi; no hace falta añadirlo.');
      if (!config || typeof config.command !== 'string' || !config.command.trim()) throw new Error(`«${name}» necesita "command".`);
      if (config.args !== undefined && !Array.isArray(config.args)) throw new Error(`"args" de «${name}» debe ser una lista.`);
    }
    fs.mkdirSync(layout.voxiDataRoot, { recursive: true });
    fs.writeFileSync(serversFile, JSON.stringify(data, null, 2));
    for (const client of external.values()) client.close();
    external.clear(); toolsCache = null;
    return { saved: true, servers: Object.keys(data.mcpServers) };
  }

  // ---------- Herramientas ------------------------------------------------------------------------------------
  function compactSchema(schema, local) {
    const copy = JSON.parse(JSON.stringify(schema || { type: 'object', properties: {} }));
    const visit = node => {
      if (!node || typeof node !== 'object') return;
      if (node.properties) {
        for (const key of Object.keys(node.properties)) {
          if (local && TRIMMED_FIELDS.has(key)) { delete node.properties[key]; continue; }
          visit(node.properties[key]);
        }
        if (Array.isArray(node.required)) node.required = node.required.filter(key => key in node.properties);
      }
      if (node.items) visit(node.items);
      if (typeof node.description === 'string') node.description = node.description.slice(0, 160);
      delete node.additionalProperties; delete node.default;
    };
    visit(copy);
    return copy;
  }
  async function tools() {
    if (toolsCache) return toolsCache;
    const list = [];
    for (const tool of voiceTools.tools) {
      if (HIDDEN_TOOLS.has(tool.name)) continue;
      list.push({ name: tool.name, title: tool.title || tool.name, description: tool.description, parameters: compactSchema(tool.inputSchema, true), readOnly: tool.annotations?.readOnlyHint === true, destructive: tool.annotations?.destructiveHint === true, run: args => voiceTools.call(tool.name, args) });
    }
    const errors = [];
    for (const [server, config] of Object.entries(readServers().mcpServers)) {
      try {
        let client = external.get(server);
        if (!client) { client = new McpStdioClient(server, config); external.set(server, client); }
        await client.connect();
        for (const tool of (await client.listTools()).slice(0, 25)) {
          if (!/^[A-Za-z0-9_.-]{1,48}$/.test(tool.name || '')) continue;
          list.push({ name: `${server}__${tool.name}`.replace(/[^A-Za-z0-9_-]/g, '_').slice(0, 64), title: `${tool.title || tool.name} (${server})`, description: String(tool.description || '').slice(0, 200), parameters: compactSchema(tool.inputSchema, false), readOnly: tool.annotations?.readOnlyHint === true, destructive: tool.annotations?.destructiveHint !== false && tool.annotations?.readOnlyHint !== true, external: server, run: args => client.callTool(tool.name, args) });
        }
      } catch (error) { errors.push(`${server}: ${error.message}`); external.get(server)?.close(); external.delete(server); }
    }
    toolsCache = { list, byName: new Map(list.map(tool => [tool.name, tool])), errors };
    return toolsCache;
  }

  const clip = (text, size) => { text = String(text ?? ''); return text.length > size ? text.slice(0, size) + '…' : text; };
  function describeCall(tool, args) {
    const a = args || {};
    const voice = a.engine === 'clone' ? `voz clonada «${a.profile || '?'}»` : `${a.engine || 'edge'}${a.voice ? ' · ' + a.voice : ''}`;
    switch (tool.name) {
      case 'voice_generate_audition': return `Generar una prueba de voz con ${voice}: «${clip(a.text, 120)}»`;
      case 'voice_generate_narration': return `Generar una narración con ${voice}${a.output_profile ? ' en ' + a.output_profile : ''}: «${clip(a.text, 160)}»`;
      case 'voice_generate_batch': return `Generar ${Array.isArray(a.scenes) ? a.scenes.length : '?'} narraciones por escenas`;
      case 'voice_transcribe': return `Transcribir ${path.basename(String(a.input_path || '?'))} con ${a.engine === 'fasterwhisper' ? 'faster-whisper' : 'Whisper.cpp'}`;
      case 'voice_convert_audio': return `Convertir ${path.basename(String(a.input_path || '?'))} a ${a.profile || '?'}`;
      case 'voice_merge_audio': return `${a.mode === 'mix' ? 'Mezclar' : 'Unir uno tras otro'} ${(a.input_paths || []).map(p => path.basename(String(p))).join(', ')}`;
      case 'voice_split_audio': return `Dividir ${path.basename(String(a.input_path || '?'))} en ${(a.split_points || []).join(' s, ')} s`;
      case 'voice_render_audio': return `Editar ${path.basename(String(a.input_path || '?'))}${a.effect && a.effect !== 'none' ? ' con efecto ' + a.effect : ''}${a.cuts?.length ? `, ${a.cuts.length} recorte(s)` : ''}${a.volume ? `, volumen ${a.volume}%` : ''}`;
      default: return `${tool.title}: ${clip(Object.entries(a).map(([k, v]) => `${k}=${typeof v === 'object' ? JSON.stringify(v) : v}`).join(', '), 220) || 'sin datos'}`;
    }
  }
  function summarize(name, result) {
    if (name === 'voice_catalog' && result?.engines) {
      return JSON.stringify({ engines: result.engines.map(engine => ({ id: engine.id, available: engine.available, voices: Array.isArray(engine.voices) ? engine.voices.slice(0, 24).map(v => typeof v === 'string' ? v : `${v.short_name} (${v.gender || ''})`) : undefined, total_voices: Array.isArray(engine.voices) ? engine.voices.length : undefined, profiles: engine.profiles })), output_profiles: result.output_profiles });
    }
    if (name === 'voice_analyze_audio' && result) return JSON.stringify({ path: result.path, duration: result.duration });
    const text = typeof result === 'string' ? result : JSON.stringify(result);
    return text.length > RESULT_LIMIT ? text.slice(0, RESULT_LIMIT) + '… (recortado)' : text;
  }
  function audioOf(result) {
    const candidates = [result?.audio_path, result?.path, ...(Array.isArray(result?.files) ? result.files.map(f => f.path) : [])].filter(p => typeof p === 'string' && AUDIO_FILE.test(p));
    const file = candidates.find(p => fs.existsSync(p));
    return file ? { path: file, url: pathToUrl(file) } : null;
  }

  // ---------- Conversación ------------------------------------------------------------------------------------
  async function complete(toolset) {
    const response = await fetchImpl(`http://127.0.0.1:${port}/v1/chat/completions`, {
      method: 'POST', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        messages: [{ role: 'system', content: SYSTEM_PROMPT }, ...messages],
        tools: toolset.list.map(tool => ({ type: 'function', function: { name: tool.name, description: tool.description, parameters: tool.parameters } })),
        tool_choice: 'auto', temperature: 0.3, max_tokens: 700, cache_prompt: true, ...NO_THINKING
      })
    });
    const json = await response.json().catch(() => null);
    if (!response.ok || !json?.choices) throw new Error('El motor de Voxi respondió con un error' + (json?.error?.message ? ': ' + json.error.message : ''));
    return json.choices[0].message || {};
  }
  // Algunos modelos pequeños escriben la llamada en el texto (<tool_call>{…}</tool_call>) en vez de usar tool_calls.
  function readCalls(message) {
    let content = String(message.content || '').replace(/<think>[\s\S]*?<\/think>/g, '').trim();
    let calls = Array.isArray(message.tool_calls) ? message.tool_calls.map(call => ({ id: call.id || crypto.randomUUID(), name: call.function?.name, raw: call.function?.arguments })) : [];
    if (!calls.length) {
      for (const match of content.matchAll(/<tool_call>\s*([\s\S]*?)\s*<\/tool_call>/g)) {
        try { const data = JSON.parse(match[1]); calls.push({ id: crypto.randomUUID(), name: data.name, raw: data.arguments }); } catch (_) {}
      }
      if (calls.length) content = content.replace(/<tool_call>[\s\S]*?<\/tool_call>/g, '').trim();
    }
    calls = calls.slice(0, 4).map(call => {
      let args = call.raw;
      if (typeof args === 'string') { try { args = JSON.parse(args || '{}'); } catch (_) { args = null; } }
      return { id: call.id, name: String(call.name || ''), args: args && typeof args === 'object' && !Array.isArray(args) ? args : null };
    });
    return { content, calls };
  }
  function trimHistory() {
    // Contexto pequeño: conserva las últimas ~14 entradas sin cortar entre una llamada y su resultado.
    while (messages.length > 14) {
      messages.shift();
      while (messages.length && messages[0].role !== 'user') messages.shift();
    }
  }

  function publicPending() {
    if (!paused) return null;
    const call = paused.calls[paused.index];
    const tool = paused.toolset.byName.get(call.name);
    return { id: paused.id, name: call.name, title: tool.title, summary: describeCall(tool, call.args), external: tool.external || null, destructive: !!tool.destructive, args: call.args };
  }

  async function runCall(call, toolset, emit, events) {
    const tool = toolset.byName.get(call.name);
    let content;
    if (!tool) content = `Error: la herramienta ${call.name} no existe.`;
    else if (!call.args) content = 'Error: argumentos no válidos (deben ser un objeto JSON).';
    else {
      emit({ type: 'tool-start', name: tool.name, title: tool.title });
      try {
        const result = await tool.run(call.args);
        content = summarize(tool.name, result);
        const event = { type: 'tool-end', name: tool.name, title: tool.title, ok: true, audio: tool.readOnly ? null : audioOf(result) };
        events.push(event); emit(event);
      } catch (error) {
        content = 'Error: ' + error.message;
        const event = { type: 'tool-end', name: tool.name, title: tool.title, ok: false, error: error.message };
        events.push(event); emit(event);
      }
    }
    messages.push({ role: 'tool', tool_call_id: call.id, content });
  }

  // Ejecuta llamadas pendientes y rondas del modelo hasta tener respuesta o necesitar permiso.
  async function proceed(toolset, queue, emit, events, rounds) {
    for (;;) {
      while (queue.calls.length > queue.index) {
        const call = queue.calls[queue.index];
        const tool = toolset.byName.get(call.name);
        if (tool && call.args && !tool.readOnly && !allowSession.has(tool.name)) {
          paused = { id: crypto.randomUUID(), toolset, rounds, ...queue };
          emit({ type: 'state', state: 'waiting' });
          return { reply: null, events, pending: publicPending() };
        }
        queue.index++;
        await runCall(call, toolset, emit, events);
      }
      if (rounds >= MAX_ROUNDS) return { reply: 'He llegado al límite de pasos para esta petición. ¿Seguimos con otra?', events, pending: null };
      emit({ type: 'state', state: 'thinking' });
      const message = await complete(toolset);
      rounds++;
      const { content, calls } = readCalls(message);
      if (!calls.length) {
        const reply = content || 'Listo.';
        messages.push({ role: 'assistant', content: reply });
        trimHistory();
        return { reply, events, pending: null };
      }
      messages.push({ role: 'assistant', content: content || '', tool_calls: calls.map(call => ({ id: call.id, type: 'function', function: { name: call.name, arguments: JSON.stringify(call.args || {}) } })) });
      queue = { calls, index: 0 };
    }
  }

  // Si algo falla a mitad, cada llamada anunciada por el modelo necesita su resultado o la siguiente petición se rompe.
  function sealDangling() {
    paused = null;
    for (let i = messages.length - 1; i >= 0; i--) {
      const message = messages[i];
      if (message.role === 'user') return;
      if (message.role !== 'assistant' || !message.tool_calls) continue;
      const answered = new Set(messages.slice(i + 1).filter(m => m.role === 'tool').map(m => m.tool_call_id));
      for (const call of message.tool_calls) if (!answered.has(call.id)) messages.push({ role: 'tool', tool_call_id: call.id, content: 'No se ha ejecutado por un error.' });
      return;
    }
  }

  async function guarded(task, emit) {
    if (busy) throw new Error('Voxi todavía está con la petición anterior.');
    busy = true;
    try {
      if (state !== 'ready') { emit({ type: 'state', state: 'starting' }); await start(); }
      return await task();
    } catch (error) {
      sealDangling();
      emit({ type: 'state', state: 'error' });
      throw error;
    } finally { busy = false; }
  }

  function contextLine(context = {}) {
    const parts = [];
    if (context.audioPath) parts.push(`audio activo = ${context.audioPath}`);
    if (context.screen) parts.push(`pantalla = ${context.screen}`);
    if (context.project) parts.push(`proyecto = ${context.project}`);
    return parts.length ? `\n\nCONTEXTO: ${parts.join(' · ')}` : '';
  }

  async function send({ text, context } = {}, emit = () => {}) {
    if (typeof text !== 'string' || !text.trim()) throw new Error('Escribe un mensaje para Voxi.');
    if (paused) throw new Error('Antes responde a la acción que Voxi te ha propuesto.');
    return guarded(async () => {
      const toolset = await tools();
      messages.push({ role: 'user', content: text.trim().slice(0, 1500) + contextLine(context) });
      const result = await proceed(toolset, { calls: [], index: 0 }, emit, [], 0);
      if (toolset.errors.length) result.warnings = toolset.errors;
      return result;
    }, emit);
  }

  async function confirm({ id, approve, remember } = {}, emit = () => {}) {
    if (!paused || paused.id !== id) throw new Error('Esa propuesta ya no está disponible.');
    const current = paused; paused = null;
    return guarded(async () => {
      const call = current.calls[current.index];
      const tool = current.toolset.byName.get(call.name);
      const events = [];
      current.index++;
      if (approve) {
        if (remember && !tool.destructive) allowSession.add(tool.name);
        await runCall(call, current.toolset, emit, events);
      } else {
        messages.push({ role: 'tool', tool_call_id: call.id, content: 'El usuario no ha autorizado esta acción. No la repitas salvo que te lo pida.' });
      }
      return proceed(current.toolset, { calls: current.calls, index: current.index }, emit, events, current.rounds);
    }, emit);
  }

  function reset() { messages = []; paused = null; allowSession.clear(); return status(); }
  async function shutdown() { for (const client of external.values()) client.close(); external.clear(); await stopAndWait(); }

  return { status, start, stop, stopAndWait, shutdown, send, confirm, reset, tools, readSettings, saveSettings, serversText, saveServers, readManifest, SYSTEM_PROMPT };
}

module.exports = { createVoxiService, SYSTEM_PROMPT, HIDDEN_TOOLS };
