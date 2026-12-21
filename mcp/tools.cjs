'use strict';
// Herramientas MCP de Voice Studio. Las usa el servidor stdio (mcp/server.cjs) para Claude, Codex u otros clientes,
// y Voxi dentro de la app con el mismo puente Python que la ventana.
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');

const MANUAL_ROOT = path.join(__dirname, 'manual');

function safeName(value, fallback = 'narracion') {
  const cleaned = String(value || fallback).normalize('NFKD').replace(/[\u0300-\u036f]/g, '').replace(/[^A-Za-z0-9._-]+/g, '_').replace(/^[._]+|[._]+$/g, '');
  return (cleaned || fallback).slice(0, 80);
}
function sha256(file) {
  return new Promise((resolve, reject) => {
    const hash = crypto.createHash('sha256');
    fs.createReadStream(file).on('data', chunk => hash.update(chunk)).on('error', reject).on('end', () => resolve(hash.digest('hex')));
  });
}
function uniqueTarget(directory, stem, extension) {
  fs.mkdirSync(directory, { recursive: true });
  let target = path.join(directory, stem + extension);
  for (let index = 2; fs.existsSync(target); index++) target = path.join(directory, `${stem}_${index}${extension}`);
  return target;
}
function profileExtension(profile, source) {
  if (profile?.includes('wav') || profile === 'asterisk_pack') return '.wav';
  if (profile === 'ulaw_8k') return '.ulaw'; if (profile === 'alaw_8k') return '.alaw';
  if (profile === 'sln_8k') return '.sln'; if (profile === 'sln16') return '.sln16';
  return path.extname(source) || '.mp3';
}

const adjustmentProperties = {
  rate: { type: 'number', minimum: -50, maximum: 50, description: 'Velocidad en porcentaje.' },
  pitch: { type: 'number', minimum: -100, maximum: 100, description: 'Tono en Hz.' },
  volume: { type: 'number', minimum: -50, maximum: 50, description: 'Volumen en porcentaje.' }
};
const generationProperties = {
  text: { type: 'string', description: 'Texto que se pronuncia.' },
  engine: { type: 'string', enum: ['edge', 'azure', 'qwen', 'melo', 'matxa', 'clone'], description: 'Motor de voz.' },
  voice: { type: 'string', description: 'Voz del motor (p. ej. es-ES-ElviraNeural en Edge).' },
  language: { type: 'string' }, model: { type: 'string' }, instruct: { type: 'string', description: 'Estilo (solo Qwen).' },
  profile: { type: 'string', description: 'Perfil guardado para engine=clone.' }, clone_engine: { type: 'string', enum: ['qwen', 'openvoice'] },
  accent: { type: 'string' }, speed: { type: 'number' }, temperature: { type: 'number' }, length_scale: { type: 'number' },
  ...adjustmentProperties, output_profile: { type: 'string' }, output_directory: { type: 'string' }, name: { type: 'string' },
  cinema_project: { type: 'string' }, scene_id: { type: 'string' }, track_name: { type: 'string' }, position_seconds: { type: 'number' }, target_duration: { type: 'number' }
};
const READ = { readOnlyHint: true, destructiveHint: false };
const WRITE = { readOnlyHint: false, destructiveHint: false };
const DESTROY = { readOnlyHint: false, destructiveHint: true };
const object = (properties = {}, required = []) => ({ type: 'object', properties, ...(required.length ? { required } : {}), additionalProperties: false });

const TOOLS = [
  { name: 'voice_studio_status', title: 'Estado del motor', description: 'Comprueba runtime, motores y carpetas de Voice Studio.', inputSchema: object(), annotations: READ },
  { name: 'voice_catalog', title: 'Catálogo de voces', description: 'Consulta motores, modelos, idiomas, voces, perfiles y formatos realmente disponibles. Debe usarse antes de elegir una voz.', inputSchema: object({ engine: { type: 'string' }, include_voices: { type: 'boolean', default: true }, locale: { type: 'string', description: 'Filtra las voces Edge por idioma, p. ej. es-ES.' } }), annotations: READ },
  { name: 'voice_generate_audition', title: 'Prueba de voz', description: 'Genera una prueba corta para que el usuario pueda escoger narrador.', inputSchema: object(generationProperties, ['text', 'engine', 'voice']), annotations: WRITE },
  { name: 'voice_generate_narration', title: 'Generar narración', description: 'Genera una narración y un manifiesto con metadatos listos para Cinema Studio.', inputSchema: object(generationProperties, ['text', 'engine']), annotations: WRITE },
  { name: 'voice_generate_batch', title: 'Narraciones por escenas', description: 'Inicia la generación asíncrona de narraciones por escenas.', inputSchema: object({ defaults: { type: 'object', properties: generationProperties }, scenes: { type: 'array', minItems: 1, items: { type: 'object', required: ['text'], properties: generationProperties } } }, ['scenes']), annotations: WRITE },
  { name: 'voice_job_status', title: 'Progreso de un lote', description: 'Consulta progreso y resultados de una generación por escenas.', inputSchema: object({ job_id: { type: 'string' } }, ['job_id']), annotations: READ },
  { name: 'voice_analyze_audio', title: 'Analizar audio', description: 'Analiza duración y forma de onda de un audio.', inputSchema: object({ path: { type: 'string' } }, ['path']), annotations: READ },
  { name: 'voice_list_clone_profiles', title: 'Perfiles de clonación', description: 'Lista perfiles de clonación disponibles.', inputSchema: object(), annotations: READ },
  { name: 'voice_save_clone_profile', title: 'Guardar perfil de clonación', description: 'Crea un perfil local autorizado a partir de un WAV y su transcripción exacta.', inputSchema: object({ name: { type: 'string' }, sample_path: { type: 'string' }, reference_text: { type: 'string' }, language: { type: 'string', default: 'es' } }, ['name', 'sample_path', 'reference_text']), annotations: WRITE },
  { name: 'voice_transcribe', title: 'Transcribir audio', description: 'Transcribe un audio con Whisper.cpp o faster-whisper.', inputSchema: object({ input_path: { type: 'string' }, engine: { type: 'string', enum: ['whispercpp', 'fasterwhisper'] }, language: { type: 'string', default: 'auto' }, translate: { type: 'boolean' }, model: { type: 'string' }, executable: { type: 'string' } }, ['input_path', 'engine']), annotations: WRITE },
  { name: 'voice_convert_audio', title: 'Convertir audio', description: 'Convierte un audio a uno de los perfiles devueltos por voice_catalog.', inputSchema: object({ input_path: { type: 'string' }, profile: { type: 'string' }, name: { type: 'string' } }, ['input_path', 'profile']), annotations: WRITE },
  { name: 'voice_merge_audio', title: 'Fusionar audios', description: 'Fusiona varios audios en secuencia o mezcla.', inputSchema: object({ input_paths: { type: 'array', minItems: 2, items: { type: 'string' } }, mode: { type: 'string', enum: ['append', 'mix'], default: 'append' }, name: { type: 'string' } }, ['input_paths']), annotations: WRITE },
  { name: 'voice_split_audio', title: 'Dividir audio', description: 'Divide un audio en los puntos indicados en segundos.', inputSchema: object({ input_path: { type: 'string' }, split_points: { type: 'array', items: { type: 'number' } }, duration: { type: 'number' }, name: { type: 'string' } }, ['input_path', 'split_points']), annotations: WRITE },
  { name: 'voice_render_audio', title: 'Editar audio', description: 'Aplica recortes, volumen y efectos configurados a un audio.', inputSchema: object({ input_path: { type: 'string' }, duration: { type: 'number' }, cuts: { type: 'array', items: { type: 'array', minItems: 2, maxItems: 2, items: { type: 'number' } } }, volume: { type: 'number' }, effect: { type: 'string', enum: ['none', 'radio', 'echo', 'robot', 'bitcrusher', 'warm'] }, fx: { type: 'object' }, name: { type: 'string' } }, ['input_path']), annotations: WRITE },
  { name: 'voice_project_list', title: 'Lista de proyectos', description: 'Lista proyectos TACVS locales.', inputSchema: object(), annotations: READ },
  { name: 'voice_project_read', title: 'Leer proyecto', description: 'Lee un proyecto TACVS local completo.', inputSchema: object({ project: { type: 'string' } }, ['project']), annotations: READ },
  { name: 'voice_project_save', title: 'Guardar proyecto', description: 'Guarda un proyecto TACVS local. No sobrescribe salvo overwrite=true.', inputSchema: object({ name: { type: 'string' }, project: { type: 'object' }, overwrite: { type: 'boolean', default: false } }, ['name', 'project']), annotations: WRITE },
  { name: 'voice_project_delete', title: 'Borrar proyecto', description: 'Borra un proyecto local solo con confirm="BORRAR".', inputSchema: object({ project: { type: 'string' }, confirm: { type: 'string', enum: ['BORRAR'] } }, ['project', 'confirm']), annotations: DESTROY }
];

function createVoiceStudioTools({ bridge, layout }) {
  const jobs = new Map();
  const manifestRoot = path.join(layout.mcpRoot, 'manifests');
  for (const directory of [layout.outputRoot, layout.mcpRoot, manifestRoot, layout.projectsRoot]) fs.mkdirSync(directory, { recursive: true });

  async function finalizeAudio(result, args, kind) {
    let audio = result;
    if (args.output_profile && !['original', 'source'].includes(args.output_profile)) {
      audio = await bridge.request('audio:convert', { input_path: result.path, profile: args.output_profile, name: safeName(args.name || kind) });
      if (audio.files?.length) audio = audio.files[0];
    }
    const source = audio.path;
    const directory = args.output_directory ? path.resolve(args.output_directory) : path.join(layout.outputRoot, 'mcp');
    const target = uniqueTarget(directory, safeName(args.name || kind), profileExtension(args.output_profile, source));
    fs.copyFileSync(source, target);
    const analysis = await bridge.request('audio:analyze', { input_path: target, peaks: false });
    const manifest = {
      schema: 'lqtac.voice-asset.v1', id: crypto.randomUUID(), created_at: new Date().toISOString(), kind,
      audio_path: target, duration: analysis.duration, sha256: await sha256(target), text: args.text,
      engine: args.engine, model: args.model || null, language: args.language || null, voice: args.voice || args.profile || null,
      accent: args.accent || null, style: args.instruct || args.style || null,
      adjustments: { rate: args.rate ?? 0, pitch_hz: args.pitch ?? 0, volume: args.volume ?? 0 },
      output_profile: args.output_profile || 'original',
      cinema: { project: args.cinema_project || null, scene_id: args.scene_id || null, track_name: args.track_name || 'Narración', position_seconds: args.position_seconds ?? null, target_duration: args.target_duration ?? null }
    };
    const manifestPath = path.join(manifestRoot, manifest.id + '.json');
    fs.writeFileSync(manifestPath, JSON.stringify(manifest, null, 2), 'utf8');
    return { ...manifest, manifest_path: manifestPath };
  }

  async function generate(args, kind = 'narration') {
    if (!args.text?.trim()) throw new Error('Falta el texto que debe pronunciarse.');
    if (!args.engine) throw new Error('Falta engine. Consulta primero voice_catalog.');
    const signedValue = (value, unit) => `${Number(value || 0) >= 0 ? '+' : ''}${Number(value || 0)}${unit}`;
    const payload = { ...args, text: args.text.trim(), name: safeName(args.name || kind), rate: signedValue(args.rate, '%'), pitch: signedValue(args.pitch, 'Hz'), volume: signedValue(args.volume, '%') };
    const result = args.engine === 'clone'
      ? await bridge.request('clone:generate', { ...payload, profile: args.profile, engine: args.clone_engine || 'qwen' })
      : await bridge.request('voice:generate', payload);
    return finalizeAudio(result, args, kind);
  }

  function startBatch(args) {
    if (!Array.isArray(args.scenes) || !args.scenes.length) throw new Error('scenes debe contener al menos una escena.');
    const id = crypto.randomUUID();
    const job = { id, state: 'queued', created_at: new Date().toISOString(), total: args.scenes.length, completed: 0, results: [], errors: [] };
    jobs.set(id, job);
    (async () => {
      job.state = 'running'; job.started_at = new Date().toISOString();
      for (let index = 0; index < args.scenes.length; index++) {
        const scene = args.scenes[index];
        try { job.results.push(await generate({ ...args.defaults, ...scene, name: scene.name || `escena_${index + 1}`, scene_id: scene.scene_id || String(index + 1) }, 'scene_narration')); }
        catch (error) { job.errors.push({ index, scene_id: scene.scene_id || String(index + 1), error: error.message }); }
        job.completed = index + 1;
      }
      job.state = job.errors.length ? (job.results.length ? 'completed_with_errors' : 'failed') : 'completed';
      job.finished_at = new Date().toISOString();
    })();
    return job;
  }

  function projectFile(value) {
    const requested = String(value || '').trim();
    const target = path.isAbsolute(requested) ? path.resolve(requested) : path.join(layout.projectsRoot, safeName(requested, 'proyecto') + '.tacvs');
    const root = path.resolve(layout.projectsRoot) + path.sep;
    if (!path.resolve(target).startsWith(root) || path.extname(target).toLowerCase() !== '.tacvs') throw new Error('El proyecto debe estar dentro de la carpeta local de proyectos y usar .tacvs.');
    return target;
  }
  function listProjects() {
    return fs.readdirSync(layout.projectsRoot, { withFileTypes: true }).filter(item => item.isFile() && item.name.toLowerCase().endsWith('.tacvs')).map(item => {
      const file = path.join(layout.projectsRoot, item.name); let data = {};
      try { data = JSON.parse(fs.readFileSync(file, 'utf8')); } catch (_) {}
      return { name: data.project_name || path.basename(item.name, '.tacvs'), path: file, updated_at: data.updated_at || fs.statSync(file).mtime.toISOString(), creation: data.creation || null, takes: Array.isArray(data.takes) ? data.takes.length : 0 };
    });
  }

  async function catalog(args) {
    const result = await bridge.request('voice:catalog', args);
    // Un cliente con poco contexto (Voxi) no necesita las ~400 voces Edge: filtra por idioma si lo pide.
    if (args.locale) for (const engine of result.engines || []) {
      if (engine.id === 'edge' && Array.isArray(engine.voices)) engine.voices = engine.voices.filter(voice => String(voice.locale || '').toLowerCase().startsWith(String(args.locale).toLowerCase()));
    }
    return result;
  }

  const handlers = {
    voice_studio_status: async () => ({ ...(await bridge.request('status')), mcp: { source_root: layout.sourceRoot, output_root: layout.outputRoot } }),
    voice_catalog: catalog,
    voice_generate_audition: args => generate({ ...args, text: String(args.text || '').slice(0, 600), name: args.name || 'prueba_voz' }, 'audition'),
    voice_generate_narration: args => generate(args, 'narration'),
    voice_generate_batch: args => startBatch(args),
    voice_job_status: args => { const job = jobs.get(args.job_id); if (!job) throw new Error('Trabajo no encontrado en esta sesión MCP.'); return job; },
    voice_analyze_audio: args => bridge.request('audio:analyze', { input_path: args.path }),
    voice_list_clone_profiles: () => bridge.request('clone:list_profiles'),
    voice_save_clone_profile: args => bridge.request('clone:save_profile', args),
    voice_transcribe: args => bridge.request('stt:transcribe', args),
    voice_convert_audio: args => bridge.request('audio:convert', args),
    voice_merge_audio: args => bridge.request('audio:merge', { ...args, mode: args.mode === 'mix' ? 'mix' : 'concat' }),
    voice_split_audio: args => bridge.request('audio:split', args),
    voice_render_audio: args => bridge.request('audio:render', args),
    voice_project_list: () => ({ projects: listProjects(), root: layout.projectsRoot }),
    voice_project_read: args => { const file = projectFile(args.project); if (!fs.existsSync(file)) throw new Error('Proyecto no encontrado.'); return { path: file, project: JSON.parse(fs.readFileSync(file, 'utf8')) }; },
    voice_project_save: args => {
      const file = projectFile(args.name);
      if (fs.existsSync(file) && !args.overwrite) throw new Error('El proyecto ya existe. Confirma overwrite=true para sustituirlo.');
      const data = { ...args.project, project_format: 'tacvs', project_name: args.project?.project_name || args.name, updated_at: new Date().toISOString() };
      fs.writeFileSync(file, JSON.stringify(data, null, 2), 'utf8');
      return { path: file, project: data };
    },
    voice_project_delete: args => {
      if (args.confirm !== 'BORRAR') throw new Error('Confirmación no válida.');
      const file = projectFile(args.project); if (!fs.existsSync(file)) throw new Error('Proyecto no encontrado.');
      fs.unlinkSync(file); return { deleted: true, path: file };
    }
  };

  async function call(name, args = {}) {
    const handler = handlers[name];
    if (!handler) throw new Error(`Herramienta desconocida: ${name}`);
    return handler(args || {});
  }

  const manualFiles = fs.existsSync(MANUAL_ROOT) ? fs.readdirSync(MANUAL_ROOT).filter(name => name.endsWith('.md')) : [];
  const resources = manualFiles.map(name => ({ uri: `voice-studio://manual/${name.replace(/\.md$/, '')}`, name: name.replace(/\.md$/, '').replaceAll('-', ' '), mimeType: 'text/markdown' }));
  resources.push({ uri: 'voice-studio://capabilities', name: 'Capacidades actuales de Voice Studio', mimeType: 'application/json' });
  async function readResource(uri) {
    if (uri === 'voice-studio://capabilities') return JSON.stringify(await bridge.request('voice:catalog', { include_voices: false }), null, 2);
    const prefix = 'voice-studio://manual/';
    if (!uri.startsWith(prefix)) throw new Error('Recurso no encontrado.');
    const target = path.join(MANUAL_ROOT, uri.slice(prefix.length) + '.md');
    if (!path.resolve(target).startsWith(path.resolve(MANUAL_ROOT) + path.sep) || !fs.existsSync(target)) throw new Error('Capítulo no encontrado.');
    return fs.readFileSync(target, 'utf8');
  }

  return { tools: TOOLS, call, resources, readResource };
}

module.exports = { TOOLS, createVoiceStudioTools, safeName };
