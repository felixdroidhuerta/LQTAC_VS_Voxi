'use strict';
// Bucle de Voxi con un llama-server simulado: qué herramientas ve, cuáles ejecuta solo y cuáles esperan permiso.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { EventEmitter } = require('node:events');
const { createVoxiService } = require('../core/voxi-service.cjs');
const { TOOLS } = require('../mcp/tools.cjs');
const { tempDir } = require('./helpers.cjs');

function setup(script) {
  const root = tempDir('voxi-');
  const voxiRoot = path.join(root, 'voxi');
  fs.mkdirSync(path.join(voxiRoot, 'runtime'), { recursive: true }); fs.mkdirSync(path.join(voxiRoot, 'models'));
  fs.writeFileSync(path.join(voxiRoot, 'runtime', 'llama-server.exe'), ''); fs.writeFileSync(path.join(voxiRoot, 'models', 'qwen3.gguf'), '');
  fs.writeFileSync(path.join(voxiRoot, 'voxi.json'), JSON.stringify({ version: '1.0.0', engine: 'llama.cpp + Qwen3-1.7B', runtime: 'runtime/llama-server.exe', model: 'models/qwen3.gguf' }));
  const audio = path.join(root, 'salida.mp3'); fs.writeFileSync(audio, 'mp3');
  const calls = [];
  const voiceTools = { tools: TOOLS, call: async (name, args) => { calls.push({ name, args }); if (name === 'voice_catalog') return { engines: [{ id: 'edge', available: true, voices: [{ short_name: 'es-ES-ElviraNeural', locale: 'es-ES', gender: 'Female' }] }], output_profiles: ['mp3'] }; if (name === 'voice_generate_narration') return { audio_path: audio, duration: 2 }; throw new Error('herramienta no simulada'); } };
  const requests = [];
  const fetchImpl = async (url, options) => {
    if (url.endsWith('/health')) return new Response(JSON.stringify({ status: 'ok' }));
    const body = JSON.parse(options.body); requests.push(body);
    const message = script.shift();
    if (!message) throw new Error('el guion del modelo se ha acabado');
    return new Response(JSON.stringify({ choices: [{ message }] }));
  };
  const spawned = [];
  const spawnImpl = (command, args) => { const child = new EventEmitter(); child.pid = 4242; child.exitCode = null; child.signalCode = null; child.stdout = new EventEmitter(); child.stderr = new EventEmitter(); child.kill = () => { child.signalCode = 'SIGTERM'; child.emit('exit'); }; spawned.push({ command, args }); return child; };
  const layout = { voxiRoot, voxiDataRoot: path.join(root, 'data', 'voxi') };
  const voxi = createVoxiService({ layout, voiceTools, fetchImpl, spawnImpl, pathToUrl: p => 'file://' + p });
  return { voxi, calls, requests, spawned, audio };
}
const toolCall = (name, args, id = 'c1') => ({ role: 'assistant', content: '', tool_calls: [{ id, type: 'function', function: { name, arguments: JSON.stringify(args) } }] });

test('consulta el catálogo sola y responde', async () => {
  const { voxi, calls, requests, spawned } = setup([toolCall('voice_catalog', { locale: 'es-ES' }), { role: 'assistant', content: 'Tienes a Elvira en español.' }]);
  const events = [];
  const result = await voxi.send({ text: '¿qué voces hay en español?', context: { audioPath: 'C:/a.mp3' } }, event => events.push(event));
  assert.equal(result.reply, 'Tienes a Elvira en español.');
  assert.equal(result.pending, null);
  assert.deepEqual(calls.map(c => c.name), ['voice_catalog']);
  assert.ok(spawned[0].args.includes('--jinja'), 'llama-server necesita --jinja para las herramientas');
  assert.match(requests[0].messages.at(-1).content, /CONTEXTO: audio activo = C:\/a\.mp3/);
  const offered = requests[0].tools.map(t => t.function.name);
  for (const hidden of ['voice_project_delete', 'voice_save_clone_profile', 'voice_project_save']) assert.ok(!offered.includes(hidden), hidden);
  assert.ok(!JSON.stringify(requests[0].tools).includes('cinema_project'), 'los campos de Cinema Studio no se envían al modelo pequeño');
  assert.equal(requests[0].chat_template_kwargs.enable_thinking, false);
  assert.ok(events.some(e => e.type === 'tool-end' && e.ok));
});

test('generar audio espera permiso y luego lo ejecuta', async () => {
  const { voxi, calls, requests, audio } = setup([toolCall('voice_generate_narration', { text: 'Hola', engine: 'edge', voice: 'es-ES-ElviraNeural' }), { role: 'assistant', content: 'Aquí tienes tu narración.' }]);
  const first = await voxi.send({ text: 'genera hola con elvira' });
  assert.equal(first.reply, null);
  assert.match(first.pending.summary, /Generar una narración con edge · es-ES-ElviraNeural: «Hola»/);
  assert.equal(calls.length, 0, 'nada se ejecuta sin permiso');
  assert.ok(voxi.status().paused);
  await assert.rejects(voxi.send({ text: 'otra cosa' }), /Antes responde/);
  const events = [];
  const second = await voxi.confirm({ id: first.pending.id, approve: true }, event => events.push(event));
  assert.equal(second.reply, 'Aquí tienes tu narración.');
  assert.deepEqual(calls.map(c => c.name), ['voice_generate_narration']);
  const end = events.find(e => e.type === 'tool-end');
  assert.equal(end.audio.path, audio);
  const toolMessage = requests[1].messages.find(m => m.role === 'tool');
  assert.match(toolMessage.content, /salida\.mp3/);
});

test('si el usuario dice que no, la herramienta no se ejecuta y el modelo lo sabe', async () => {
  const { voxi, calls, requests } = setup([toolCall('voice_generate_narration', { text: 'Hola', engine: 'edge' }), { role: 'assistant', content: 'Vale, no lo genero.' }]);
  const first = await voxi.send({ text: 'genera hola' });
  const second = await voxi.confirm({ id: first.pending.id, approve: false });
  assert.equal(second.reply, 'Vale, no lo genero.');
  assert.equal(calls.length, 0);
  assert.match(requests[1].messages.find(m => m.role === 'tool').content, /no ha autorizado/);
});

test('«no preguntar más» vale para esa herramienta durante la conversación', async () => {
  const { voxi, calls } = setup([
    toolCall('voice_generate_narration', { text: 'Uno', engine: 'edge' }), { role: 'assistant', content: 'Uno hecho.' },
    toolCall('voice_generate_narration', { text: 'Dos', engine: 'edge' }, 'c2'), { role: 'assistant', content: 'Dos hecho.' }
  ]);
  const first = await voxi.send({ text: 'uno' });
  await voxi.confirm({ id: first.pending.id, approve: true, remember: true });
  const second = await voxi.send({ text: 'dos' });
  assert.equal(second.reply, 'Dos hecho.');
  assert.equal(calls.length, 2);
  voxi.reset();
  assert.equal(voxi.status().paused, null);
});

test('entiende llamadas escritas como <tool_call> y herramientas inventadas', async () => {
  const { voxi, calls, requests } = setup([
    { role: 'assistant', content: '<tool_call>{"name":"voice_catalog","arguments":{"locale":"es"}}</tool_call>' },
    toolCall('borrar_todo', {}), { role: 'assistant', content: 'No puedo hacer eso.' }
  ]);
  const result = await voxi.send({ text: 'voces' });
  assert.equal(result.reply, 'No puedo hacer eso.');
  assert.deepEqual(calls.map(c => c.name), ['voice_catalog']);
  assert.match(requests[2].messages.filter(m => m.role === 'tool').at(-1).content, /no existe/);
});

test('sin el componente instalado lo dice claramente', async () => {
  const { voxi } = setup([]);
  fs.rmSync(path.join(voxi.status().path, 'voxi.json'));
  assert.equal(voxi.status().installed, false);
  await assert.rejects(voxi.send({ text: 'hola' }), /Configuración → Componentes/);
});

test('valida la lista de servidores MCP externos', () => {
  const { voxi } = setup([]);
  assert.throws(() => voxi.saveServers('{'), /JSON no es válido/);
  assert.throws(() => voxi.saveServers('{"mcpServers":{"vs-voxi":{"command":"x"}}}'), /ya está conectado/);
  assert.throws(() => voxi.saveServers('{"mcpServers":{"a":{}}}'), /necesita "command"/);
  assert.deepEqual(voxi.saveServers('{"mcpServers":{"cinema-studio":{"command":"C:/cs.exe","args":["x"]}}}').servers, ['cinema-studio']);
  assert.match(voxi.serversText(), /cinema-studio/);
});

test('usa herramientas de un servidor MCP externo y pide permiso para las que escriben', async () => {
  const { voxi, requests } = setup([toolCall('demo__echo', { text: 'hola' }), { role: 'assistant', content: 'Eco recibido.' }]);
  const server = path.join(tempDir('srv-'), 'server.cjs');
  fs.writeFileSync(server, `process.stdin.setEncoding('utf8');let b='';process.stdin.on('data',c=>{b+=c;let i;while((i=b.indexOf('\\n'))>=0){const l=b.slice(0,i);b=b.slice(i+1);if(!l.trim())continue;const m=JSON.parse(l);if(m.id===undefined)continue;let r;if(m.method==='initialize')r={protocolVersion:'2025-06-18',capabilities:{tools:{}},serverInfo:{name:'demo',version:'1'}};else if(m.method==='tools/list')r={tools:[{name:'echo',description:'Repite',inputSchema:{type:'object',properties:{text:{type:'string'}}}}]};else if(m.method==='tools/call')r={content:[{type:'text',text:'eco: '+m.params.arguments.text}]};process.stdout.write(JSON.stringify({jsonrpc:'2.0',id:m.id,result:r})+'\\n');}});`);
  voxi.saveServers(JSON.stringify({ mcpServers: { demo: { command: process.execPath, args: [server] } } }));
  const first = await voxi.send({ text: 'repite hola' });
  assert.equal(first.pending.external, 'demo');
  const second = await voxi.confirm({ id: first.pending.id, approve: true });
  assert.equal(second.reply, 'Eco recibido.');
  assert.ok(requests[0].tools.some(t => t.function.name === 'demo__echo'));
  assert.match(requests[1].messages.filter(m => m.role === 'tool').at(-1).content, /eco: hola/);
  await voxi.shutdown();
});
