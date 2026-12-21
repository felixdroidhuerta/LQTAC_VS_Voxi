const path = require('node:path');
const fs = require('node:fs');
const { app, BrowserWindow, ipcMain, dialog, shell, Menu, net } = require('electron');
const { pathToFileURL } = require('node:url');
const { resolveLayout, repairVenvHomes } = require('./core/paths.cjs');
const { PythonBridge } = require('./core/python-bridge.cjs');
const { createComponentService } = require('./core/components.cjs');
const { createVoiceStudioTools } = require('./mcp/tools.cjs');
const { createVoxiService } = require('./core/voxi-service.cjs');

const layout = resolveLayout({ appRoot: __dirname });
const SOURCE_ROOT = layout.sourceRoot;
const PROJECTS_ROOT = layout.projectsRoot;
const APP_TITLE = 'VS Voxi';
const SETUP_ARG = process.argv.find(arg => arg.startsWith('--install-components='));

app.setName('VS Voxi');
if (process.platform === 'win32') app.setAppUserModelId('LQTAC.VSVoxi');
if (!SETUP_ARG && !app.requestSingleInstanceLock()) app.quit();

// El motor instalado puede haberse movido de carpeta: los venv guardan rutas absolutas y se corrigen antes de usarlos.
if (layout.engineInstalled) { try { repairVenvHomes(SOURCE_ROOT); } catch (error) { console.warn('No se pudieron revisar los entornos Python:', error.message); } }

let mainWindow;
let currentProjectPath = null;
const bridge = new PythonBridge(layout);
const voiceTools = createVoiceStudioTools({ bridge, layout });
const voxi = createVoxiService({ layout, voiceTools, appVersion: app.getVersion() });
const components = createComponentService({
  layout,
  appVersion: app.getVersion(),
  http: (url, options) => net.fetch(url, options),
  // Los archivos de un componente pueden estar en uso: se detiene lo que los usa antes de sustituirlos.
  beforeReplace: async id => { if (id === 'voxi') await voxi.stopAndWait(); else bridge.stop(); }
});

ipcMain.handle('project:export', async (_event, payload) => {
  const data = structuredClone(payload);
  if (data.project_format !== 'tacvs') throw new Error('Formato de proyecto no válido.');
  const selected = await dialog.showOpenDialog(mainWindow, { title: 'Carpeta de destino del proyecto', properties: ['openDirectory', 'createDirectory'] });
  if (selected.canceled) return { canceled: true };
  const name = path.basename(projectFileName(data.project_name), '.tacvs');
  let root = path.join(selected.filePaths[0], name);
  for (let i = 2; fs.existsSync(root); i++) root = path.join(selected.filePaths[0], `${name}_${i}`);
  fs.mkdirSync(root, { recursive: true });
  for (const [i, take] of (data.takes || []).entries()) {
    const source = take._source_path || (take.clean_audio && currentProjectPath ? path.resolve(path.dirname(currentProjectPath), take.clean_audio) : null);
    if (!source || !fs.existsSync(source)) throw new Error(`No se encuentra el audio de la toma ${i + 1}.`);
    const relative = path.join('assets', `take_${i + 1}${path.extname(source)}`);
    fs.mkdirSync(path.dirname(path.join(root, relative)), { recursive: true });
    fs.copyFileSync(source, path.join(root, relative));
    take.clean_audio = relative.replaceAll(path.sep, '/'); delete take._source_path;
  }
  const filePath = path.join(root, `${name}.tacvs`);
  fs.writeFileSync(filePath, JSON.stringify(data, null, 2));
  return { filePath };
});
ipcMain.handle('audio:batch', async (event, options) => {
  const selected = options.inputs ? { canceled: false, filePaths: options.inputs } : await dialog.showOpenDialog(mainWindow, { title: options.folder ? 'Seleccionar carpeta de audio' : 'Seleccionar audios', properties: options.folder ? ['openDirectory'] : ['openFile', 'multiSelections'], filters: [{ name: 'Audio', extensions: ['mp3', 'wav', 'flac', 'ogg', 'm4a', 'aac', 'wma'] }] });
  if (selected.canceled) return { canceled: true };
  const inputs = [];
  function scan(root) { for (const entry of fs.readdirSync(root, { withFileTypes: true })) { const file = path.join(root, entry.name); if (entry.isDirectory()) scan(file); else if (entry.isFile() && /\.(mp3|wav|flac|ogg|m4a|aac|wma)$/i.test(entry.name)) inputs.push(file); } }
  if (options.folder && !options.inputs) scan(selected.filePaths[0]); else inputs.push(...selected.filePaths);
  if (!inputs.length) throw new Error('No se encontraron archivos de audio.');
  if (options.selectOnly) return { inputs, folder: options.folder ? selected.filePaths[0] : null };
  const destination = await dialog.showOpenDialog(mainWindow, { title: 'Carpeta de salida de los audios convertidos', properties: ['openDirectory', 'createDirectory'] });
  if (destination.canceled) return { canceled: true };
  const errors = []; let count = 0;
  const send = data => { if (!event.sender.isDestroyed()) event.sender.send('audio:batchProgress', data); };
  // Hasta 3 conversiones a la vez: el motor Python atiende peticiones en paralelo y FFmpeg usa un núcleo por archivo.
  let next = 0;
  async function worker() {
    while (next < inputs.length) {
      const index = next++; const input = inputs[index];
      send({ index, total: inputs.length, input, state: 'converting', directory: destination.filePaths[0] });
      try {
        const result = await bridge.request('audio:convert', { input_path: input, profile: options.profile, name: path.parse(input).name + '_convertido' });
        const stem = path.parse(input).name; const ext = path.extname(result.path);
        let target = path.join(destination.filePaths[0], stem + ext);
        for (let n = 2; fs.existsSync(target); n++) target = path.join(destination.filePaths[0], `${stem}_${n}${ext}`);
        for (const file of result.files || [result]) { let out = path.join(destination.filePaths[0], path.parse(target).name + path.extname(file.path)); for (let n = 2; fs.existsSync(out); n++) out = path.join(destination.filePaths[0], path.parse(target).name + '_' + n + path.extname(file.path)); fs.copyFileSync(file.path, out, fs.constants.COPYFILE_EXCL); }
        count++;
        send({ index, total: inputs.length, input, state: 'done' });
      } catch (error) { errors.push(`${path.basename(input)}: ${error.message}`); send({ index, total: inputs.length, input, state: 'error', error: error.message }); }
    }
  }
  await Promise.all(Array.from({ length: Math.min(3, inputs.length) }, worker));
  return { count, total: inputs.length, errors, directory: destination.filePaths[0] };
});
ipcMain.handle('help:manual', async () => {
  const manual = path.join(__dirname, 'assets', 'manual-local.pdf');
  const error = await shell.openPath(manual);
  if (error) throw new Error(error);
});
const EXTERNAL_LINKS = new Set([
  'https://portal.azure.com/#create/Microsoft.CognitiveServicesSpeechServices',
  'https://learn.microsoft.com/azure/ai-services/speech-service/overview',
  'https://github.com/felixdroidhuerta/LQTAC_VS_Voxi/releases'
]);
ipcMain.handle('app:openExternal', async (_event, requestedUrl) => {
  if (!EXTERNAL_LINKS.has(requestedUrl)) throw new Error('Enlace externo no permitido.');
  await shell.openExternal(requestedUrl);
  return true;
});
ipcMain.handle('azure:environment', () => ({
  key: process.env.SPEECH_KEY || process.env.AZURE_SPEECH_KEY || '',
  region: process.env.SPEECH_REGION || process.env.AZURE_SPEECH_REGION || '',
  voice: process.env.AZURE_SPEECH_VOICE || 'es-ES-ElviraNeural'
}));
ipcMain.handle('stt:export', async (_event, data) => {
  const result = await dialog.showSaveDialog(mainWindow, { title: 'Guardar transcripción', defaultPath: 'Transcripción.docx', filters: [{ name: 'Documento Word (.docx)', extensions: ['docx'] }, { name: 'Texto sin formato (.txt)', extensions: ['txt'] }] });
  if (result.canceled) return { canceled: true };
  const format = path.extname(result.filePath).toLowerCase() === '.txt' ? 'txt' : 'docx';
  return bridge.request('stt:export', { ...data, output_path: result.filePath, format });
});

const mcpClients = require('./mcp/clients.cjs');
const mcpCommand = () => {
  if (app.isPackaged) return process.execPath;
  const stable = path.join(__dirname, 'node_modules', 'electron', 'dist', process.platform === 'win32' ? 'electron.exe' : 'electron');
  return fs.existsSync(stable) ? stable : process.execPath;
};
async function mcpConfiguration() {
  const config = mcpClients.clients(mcpCommand());
  const directory = path.join(layout.mcpRoot, 'clients');
  fs.mkdirSync(directory, { recursive: true });
  const saved = { json: path.join(directory, 'mcp-client.json'), codex: path.join(directory, 'codex-config.toml'), claude: path.join(directory, 'claude-code.txt') };
  fs.writeFileSync(saved.json, JSON.stringify(config.configuration, null, 2));
  fs.writeFileSync(saved.codex, config.codex);
  fs.writeFileSync(saved.claude, config.claudeCommand + '\n');
  return { ...config, saved, files: { claude: mcpClients.files.claude(), codex: mcpClients.files.codex() }, status: await mcpClients.status(mcpCommand()) };
}
ipcMain.handle('mcp:config', () => mcpConfiguration());
ipcMain.handle('mcp:install', async (_event, target) => {
  if (!['claude', 'codex'].includes(target)) throw new Error('Cliente MCP no válido.');
  const file = await mcpClients.install(target, mcpCommand());
  return { file, status: await mcpClients.status(mcpCommand()) };
});

const withUrl = result => ({ ...result, url: pathToFileURL(result.path).href });
ipcMain.handle('voice:status', () => bridge.request('status'));
ipcMain.handle('stt:status', () => bridge.request('stt:status'));
ipcMain.handle('stt:transcribe', (_event, payload) => bridge.request('stt:transcribe', payload));
ipcMain.handle('voice:ping', () => bridge.request('ping'));
ipcMain.handle('voice:listVoices', () => bridge.request('edge:list_voices'));
ipcMain.handle('voice:generate', async (_event, payload) => withUrl(await bridge.request('voice:generate', payload)));
ipcMain.handle('voice:generateEdge', async (_event, payload) => withUrl(await bridge.request('edge:generate', payload)));
ipcMain.handle('clone:listProfiles', () => bridge.request('clone:list_profiles'));
ipcMain.handle('clone:saveProfile', (_event, payload) => bridge.request('clone:save_profile', payload));
ipcMain.handle('clone:generate', async (_event, payload) => withUrl(await bridge.request('clone:generate', payload)));
ipcMain.handle('audio:analyze', (_event, payload) => bridge.request('audio:analyze', payload));
ipcMain.handle('audio:render', async (_event, payload) => withUrl(await bridge.request('audio:render', payload)));
ipcMain.handle('audio:export', async (_event, payload) => {
  const extensions = { mp3: 'mp3', wav: 'wav', mp3_original: 'mp3', mp3_48k: 'mp3', wav_24k: 'wav', sln_8k: 'sln', sln16: 'sln16', universal_pack: 'mp3', asterisk_pack: 'wav', mp3_mono_96: 'mp3', wav_16k: 'wav', wav_8k: 'wav', mp3_8k: 'mp3', ulaw_8k: 'ulaw', alaw_8k: 'alaw' };
  const extension = extensions[payload.profile];
  if (!extension) throw new Error('Selecciona un formato de exportación válido.');
  const selected = await dialog.showSaveDialog(mainWindow, { title: 'Exportar audio renderizado', defaultPath: `VS Voxi.${extension}`, filters: [{ name: payload.profile, extensions: [extension] }] });
  if (selected.canceled) return { canceled: true };
  const pack = ['universal_pack', 'asterisk_pack'].includes(payload.profile);
  let outputPath = selected.filePath;
  if (pack) {
    const stem = path.parse(selected.filePath).name; let folder = path.join(path.dirname(selected.filePath), stem + '_pack');
    for (let i = 2; fs.existsSync(folder); i++) folder = path.join(path.dirname(selected.filePath), stem + '_pack_' + i);
    fs.mkdirSync(folder); outputPath = path.join(folder, path.basename(selected.filePath));
  }
  const result = await bridge.request('audio:export', { ...payload, output_path: outputPath });
  return { ...result, canceled: false };
});
ipcMain.handle('audio:merge', async (_event, payload) => withUrl(await bridge.request('audio:merge', payload)));
ipcMain.handle('audio:convert', async (_event, payload) => {
  const selected = await dialog.showSaveDialog(mainWindow, { title: 'Guardar audio convertido', defaultPath: `${payload.name || 'audio_convertido'}${({ wav: '.wav', wav_16k: '.wav', wav_8k: '.wav', ulaw_8k: '.ulaw', alaw_8k: '.alaw' })[payload.profile] || '.mp3'}` });
  if (selected.canceled) return { canceled: true };
  let outputPath = selected.filePath;
  if (['universal_pack', 'asterisk_pack'].includes(payload.profile)) {
    let folder = selected.filePath + '_pack';
    for (let i = 2; fs.existsSync(folder); i++) folder = selected.filePath + '_pack_' + i;
    fs.mkdirSync(folder); outputPath = path.join(folder, path.basename(selected.filePath));
  }
  return withUrl(await bridge.request('audio:convert', { ...payload, output_path: outputPath }));
});
ipcMain.handle('audio:idtag', async (_event, payload) => withUrl(await bridge.request('audio:idtag', payload)));
ipcMain.handle('audio:split', async (_event, payload) => {
  const result = await bridge.request('audio:split', payload);
  return { ...result, files: result.files.map(file => withUrl(file)) };
});
const audioFilters = [{ name: 'Audio', extensions: ['mp3', 'wav', 'flac', 'm4a', 'mp4', 'ogg', 'aac', 'ulaw', 'alaw', 'sln'] }];
ipcMain.handle('audio:selectFiles', async (_event, options = {}) => {
  const result = await dialog.showOpenDialog(mainWindow, { title: options.title || 'Seleccionar audios', properties: ['openFile', 'multiSelections'], filters: audioFilters });
  return result.canceled ? { canceled: true, filePaths: [] } : { canceled: false, filePaths: result.filePaths };
});
ipcMain.handle('audio:selectFile', async (_event, options = {}) => {
  const result = await dialog.showOpenDialog(mainWindow, { title: options.title || 'Seleccionar audio', properties: ['openFile'], filters: audioFilters });
  return result.canceled ? { canceled: true, filePath: null } : { canceled: false, filePath: result.filePaths[0] || null };
});
ipcMain.handle('audio:selectImageFile', async (_event, options = {}) => {
  const result = await dialog.showOpenDialog(mainWindow, { title: options.title || 'Seleccionar carátula', properties: ['openFile'], filters: [{ name: 'Imágenes', extensions: ['jpg', 'jpeg', 'png', 'webp'] }] });
  const filePath = result.filePaths[0] || null;
  return result.canceled || !filePath ? { canceled: true, filePath: null, url: null } : { canceled: false, filePath, url: pathToFileURL(filePath).href };
});
ipcMain.handle('stt:selectModel', async (_event, options = {}) => {
  const result = await dialog.showOpenDialog(mainWindow, { title: options.title || 'Seleccionar modelo STT', properties: ['openFile'], filters: [{ name: 'Modelo Whisper.cpp', extensions: ['bin', 'gguf'] }, { name: 'Todos los archivos', extensions: ['*'] }] });
  return result.canceled ? { canceled: true, filePath: null } : { canceled: false, filePath: result.filePaths[0] || null };
});
ipcMain.handle('stt:selectRuntime', async (_event, options = {}) => {
  const result = await dialog.showOpenDialog(mainWindow, { title: options.title || 'Seleccionar whisper-cli.exe', properties: ['openFile'], filters: [{ name: 'Ejecutable Whisper.cpp', extensions: ['exe'] }] });
  return result.canceled ? { canceled: true, filePath: null } : { canceled: false, filePath: result.filePaths[0] || null };
});

function projectFileName(value) {
  const clean = String(value || 'mi_proyecto').replace(/[<>:"/\\|?*]/g, '_').trim() || 'mi_proyecto';
  return clean.toLowerCase().endsWith('.tacvs') ? clean : `${clean}.tacvs`;
}
function projectPathIsInside(projectDir, target) {
  const relative = path.relative(path.resolve(projectDir), path.resolve(target));
  return relative && !relative.startsWith('..') && !path.isAbsolute(relative);
}
function ensureProjectsRoot() { fs.mkdirSync(PROJECTS_ROOT, { recursive: true }); return PROJECTS_ROOT; }
function uniqueProjectPath(fileName) {
  const cleanName = projectFileName(fileName);
  const extension = path.extname(cleanName);
  const baseName = path.basename(cleanName, extension);
  let candidate = path.join(PROJECTS_ROOT, cleanName);
  for (let index = 2; fs.existsSync(candidate); index++) candidate = path.join(PROJECTS_ROOT, `${baseName} (${index})${extension}`);
  return candidate;
}
function projectAudioPath(projectPath, relativePath) {
  if (!projectPath || typeof relativePath !== 'string') return null;
  const projectDir = path.dirname(projectPath);
  const target = path.resolve(projectDir, relativePath);
  return projectPathIsInside(projectDir, target) && fs.existsSync(target) ? target : null;
}
function projectCreationInfo(project) {
  const active = Array.isArray(project?.takes) ? project.takes.find(take => take.id === project.active_take_id) || project.takes[project.takes.length - 1] : null;
  const tts = active?.tts && typeof active.tts === 'object' ? active.tts : {};
  const creation = project?.creation && typeof project.creation === 'object' ? project.creation : {};
  return { system: String(creation.system || tts.mode || tts.engine || '—'), voice: String(creation.voice || tts.voice || tts.profile || tts.engine || '—') };
}
// La lista de proyectos analizaba con FFmpeg el audio de cada proyecto cada vez que se abría la pantalla.
// Ahora la duración se recuerda por archivo y fecha de modificación.
const summaryCache = new Map();
async function projectSummary(filePath) {
  const stat = fs.statSync(filePath);
  const cached = summaryCache.get(filePath);
  if (cached && cached.mtimeMs === stat.mtimeMs) return cached.summary;
  const project = JSON.parse(fs.readFileSync(filePath, 'utf8'));
  if (project.project_format !== 'tacvs') throw new Error('Formato no válido.');
  const active = Array.isArray(project.takes) ? project.takes.find(take => take.id === project.active_take_id) || project.takes[project.takes.length - 1] : null;
  const audioPath = projectAudioPath(filePath, active?.clean_audio);
  let duration = Number(active?.duration) || 0;
  if (audioPath && !duration) {
    try { duration = Number((await bridge.request('audio:analyze', { input_path: audioPath, peaks: false })).duration) || duration; } catch (_) {}
  }
  const creation = projectCreationInfo(project);
  const summary = { filePath, projectName: project.project_name || path.basename(filePath, '.tacvs'), updatedAt: project.updated_at || project.created_at || '', duration: Math.round(duration * 1000) / 1000, system: creation.system, voice: creation.voice, takes: Array.isArray(project.takes) ? project.takes.length : 0 };
  summaryCache.set(filePath, { mtimeMs: stat.mtimeMs, summary });
  return summary;
}
const setWindowTitle = title => { if (mainWindow && !mainWindow.isDestroyed()) mainWindow.setTitle(title); };

ipcMain.handle('project:reset', () => { currentProjectPath = null; setWindowTitle(`${APP_TITLE} — Proyecto nuevo`); return true; });
ipcMain.handle('project:save', async (_event, data) => {
  if (!data || data.project_format !== 'tacvs') throw new Error('Formato de proyecto no válido.');
  const overwrite = Boolean(data.__overwrite);
  delete data.__overwrite;
  ensureProjectsRoot();
  const requestedPath = path.join(PROJECTS_ROOT, projectFileName(data.project_name));
  if (fs.existsSync(requestedPath) && !overwrite) return { canceled: false, conflict: true, filePath: requestedPath, projectName: data.project_name };
  if (!currentProjectPath || overwrite) currentProjectPath = overwrite ? requestedPath : uniqueProjectPath(data.project_name);
  const projectDir = path.dirname(currentProjectPath);
  const assetsRoot = path.join(projectDir, `${path.basename(currentProjectPath, path.extname(currentProjectPath))}_assets`);
  for (const take of Array.isArray(data.takes) ? data.takes : []) {
    if (!take._source_path) continue;
    const source = path.resolve(String(take._source_path));
    if (!fs.existsSync(source)) throw new Error(`No existe el audio generado: ${source}`);
    const takeDir = path.join(assetsRoot, 'takes', String(take.id || 'take_001'));
    fs.mkdirSync(takeDir, { recursive: true });
    const cleanPath = path.join(takeDir, `clean${path.extname(source) || '.mp3'}`);
    fs.copyFileSync(source, cleanPath);
    take.clean_audio = path.relative(projectDir, cleanPath).replaceAll(path.sep, '/');
    delete take._source_path;
  }
  data.updated_at = new Date().toISOString().slice(0, 19).replace('T', ' ');
  fs.mkdirSync(projectDir, { recursive: true });
  fs.writeFileSync(currentProjectPath, JSON.stringify(data, null, 2), 'utf8');
  setWindowTitle(`${path.basename(currentProjectPath)} — ${APP_TITLE}`);
  return { canceled: false, filePath: currentProjectPath, data };
});
ipcMain.handle('project:list', async () => {
  ensureProjectsRoot();
  const files = fs.readdirSync(PROJECTS_ROOT, { withFileTypes: true }).filter(entry => entry.isFile() && entry.name.toLowerCase().endsWith('.tacvs')).map(entry => path.join(PROJECTS_ROOT, entry.name));
  const projects = (await Promise.all(files.map(file => projectSummary(file).catch(() => null)))).filter(Boolean);
  return projects.sort((a, b) => String(b.updatedAt).localeCompare(String(a.updatedAt)));
});
ipcMain.handle('project:open', async (_event, requestedPath) => {
  if (typeof requestedPath !== 'string' || !requestedPath.trim()) return { canceled: true };
  const filePath = path.resolve(requestedPath);
  if (!projectPathIsInside(PROJECTS_ROOT, filePath) || !filePath.toLowerCase().endsWith('.tacvs') || !fs.existsSync(filePath)) throw new Error('El proyecto debe estar dentro de la carpeta local de proyectos.');
  const data = JSON.parse(fs.readFileSync(filePath, 'utf8'));
  if (data.project_format !== 'tacvs') throw new Error('El archivo no parece un proyecto .tacvs válido.');
  currentProjectPath = filePath;
  setWindowTitle(`${path.basename(filePath)} — ${APP_TITLE}`);
  return { canceled: false, filePath, data };
});
ipcMain.handle('project:delete', async (_event, requestedPath) => {
  if (typeof requestedPath !== 'string' || !requestedPath.trim()) throw new Error('Proyecto no indicado.');
  const filePath = path.resolve(requestedPath);
  if (!projectPathIsInside(PROJECTS_ROOT, filePath) || !filePath.toLowerCase().endsWith('.tacvs')) throw new Error('Proyecto no válido.');
  if (!fs.existsSync(filePath)) return { deleted: false };
  fs.rmSync(filePath, { force: true });
  summaryCache.delete(filePath);
  const assetsDir = path.join(PROJECTS_ROOT, `${path.basename(filePath, path.extname(filePath))}_assets`);
  if (projectPathIsInside(PROJECTS_ROOT, assetsDir) && fs.existsSync(assetsDir)) fs.rmSync(assetsDir, { recursive: true, force: true });
  if (currentProjectPath && path.resolve(currentProjectPath) === filePath) { currentProjectPath = null; setWindowTitle(`${APP_TITLE} — Proyecto nuevo`); }
  return { deleted: true, filePath };
});
ipcMain.handle('project:audioInfo', (_event, relativePath) => {
  if (!currentProjectPath || typeof relativePath !== 'string') throw new Error('No hay un proyecto abierto.');
  const target = projectAudioPath(currentProjectPath, relativePath);
  if (!target) throw new Error('No se encuentra el audio de la toma.');
  return { path: target, url: pathToFileURL(target).href };
});
ipcMain.handle('voice:revealOutput', (_event, filePath) => {
  if (typeof filePath !== 'string' || !fs.existsSync(filePath)) throw new Error('No se encuentra el archivo de audio.');
  shell.showItemInFolder(filePath);
  return true;
});
ipcMain.handle('app:info', () => ({ name: app.getName(), version: app.getVersion(), sourceRoot: SOURCE_ROOT, projectsRoot: PROJECTS_ROOT, bridgeScript: layout.bridgeScript, installRoot: layout.installRoot }));

// ---------- Voxi ---------------------------------------------------------------------------------------------------
const voxiEmitter = event => data => { if (!event.sender.isDestroyed()) event.sender.send('voxi:event', data); };
ipcMain.handle('voxi:status', () => voxi.status());
ipcMain.handle('voxi:start', () => voxi.start());
ipcMain.handle('voxi:stop', async () => { await voxi.stopAndWait(); return voxi.status(); });
ipcMain.handle('voxi:send', (event, payload) => voxi.send(payload || {}, voxiEmitter(event)));
ipcMain.handle('voxi:confirm', (event, payload) => voxi.confirm(payload || {}, voxiEmitter(event)));
ipcMain.handle('voxi:reset', () => voxi.reset());
ipcMain.handle('voxi:saveSettings', (_event, patch) => voxi.saveSettings(patch || {}));
ipcMain.handle('voxi:servers', () => voxi.serversText());
ipcMain.handle('voxi:saveServers', (_event, text) => voxi.saveServers(text));
// Copia al editor (sin guardar) los servidores stdio que el usuario ya tiene en Claude Code, salvo el propio VS Voxi.
ipcMain.handle('voxi:importClaudeServers', (_event, text) => {
  let current; try { current = JSON.parse(String(text || '{}')); } catch (_) { throw new Error('Corrige primero el JSON del editor.'); }
  if (!current || typeof current.mcpServers !== 'object') current = { mcpServers: {} };
  let claude = {}; try { claude = JSON.parse(fs.readFileSync(mcpClients.files.claude(), 'utf8')).mcpServers || {}; } catch (_) { throw new Error('No se encuentra la configuración de Claude Code en este equipo.'); }
  const added = [];
  for (const [name, entry] of Object.entries(claude)) {
    if ([mcpClients.NAME, 'voice-studio'].includes(name) || current.mcpServers[name] || !entry || typeof entry.command !== 'string') continue;
    current.mcpServers[name] = { command: entry.command, ...(Array.isArray(entry.args) ? { args: entry.args } : {}), ...(entry.env ? { env: entry.env } : {}) };
    added.push(name);
  }
  return { text: JSON.stringify(current, null, 2), added };
});
let lastVoxiSpeech = null;
ipcMain.handle('voxi:speak', async (_event, text) => {
  const clean = String(text || '').replace(/\s+/g, ' ').trim().slice(0, 600);
  if (!clean) return null;
  const settings = voxi.readSettings();
  const result = await bridge.request('edge:generate', { text: clean, voice: settings.voice, rate: '+6%', pitch: '+18Hz', name: 'voxi_voz' });
  // Solo se conserva la última frase leída: no se llena la carpeta de salidas con la voz de Voxi.
  if (lastVoxiSpeech && lastVoxiSpeech !== result.path) fs.rm(lastVoxiSpeech, { force: true }, () => {});
  lastVoxiSpeech = result.path;
  return withUrl(result);
});

// ---------- Componentes opcionales ---------------------------------------------------------------------------------
const componentEmitter = event => data => { if (!event.sender.isDestroyed()) event.sender.send('components:progress', data); };
ipcMain.handle('components:status', () => components.status());
ipcMain.handle('components:check', () => components.check());
ipcMain.handle('components:install', (event, ids) => components.install(ids, componentEmitter(event)));
ipcMain.handle('components:cancel', () => { components.cancel(); return true; });
ipcMain.handle('components:uninstall', (_event, id) => components.uninstall(id, { beforeRemove: async target => { if (target === 'voxi') await voxi.stopAndWait(); else bridge.stop(); } }));
ipcMain.handle('components:revealRoot', () => { shell.openPath(layout.installRoot); return true; });

function createWindow() {
  mainWindow = new BrowserWindow({
    width: 1500, height: 940, minWidth: 1120, minHeight: 720,
    title: APP_TITLE,
    show: false,
    backgroundColor: '#0b0816',
    icon: path.join(__dirname, 'assets', 'voxi-icon.png'),
    webPreferences: { preload: path.join(__dirname, 'preload.cjs'), contextIsolation: true, nodeIntegration: false, sandbox: false, spellcheck: false }
  });
  mainWindow.once('ready-to-show', () => mainWindow.show());
  mainWindow.loadFile(path.join(__dirname, 'src', 'index.html'));
  // El motor Python tarda en arrancar: se lanza mientras se pinta la ventana para que la primera acción sea inmediata.
  mainWindow.webContents.once('did-finish-load', () => { bridge.request('ping').catch(() => {}); });
}

// Modo instalador: VS Voxi.exe --install-components=qwen,stt,voxi (lo lanza el asistente de instalación).
function createSetupWindow(ids) {
  const win = new BrowserWindow({
    width: 620, height: 520, resizable: false, title: 'VS Voxi · Componentes opcionales', show: false, backgroundColor: '#0b0816',
    icon: path.join(__dirname, 'assets', 'voxi-icon.png'),
    webPreferences: { preload: path.join(__dirname, 'preload.cjs'), contextIsolation: true, nodeIntegration: false, sandbox: false }
  });
  win.once('ready-to-show', () => win.show());
  win.loadFile(path.join(__dirname, 'src', 'setup.html'), { query: { ids: ids.join(',') } });
  win.on('closed', () => { components.cancel(); app.quit(); });
}

app.whenReady().then(() => {
  Menu.setApplicationMenu(null);
  if (SETUP_ARG) createSetupWindow(SETUP_ARG.split('=')[1].split(',').map(id => id.trim()).filter(Boolean));
  else createWindow();
  app.on('activate', () => { if (BrowserWindow.getAllWindows().length === 0) createWindow(); });
});
app.on('second-instance', () => { if (mainWindow) { if (mainWindow.isMinimized()) mainWindow.restore(); mainWindow.focus(); } });
app.on('before-quit', () => { components.cancel(); bridge.stop(); voxi.shutdown(); });
app.on('window-all-closed', () => { if (process.platform !== 'darwin') app.quit(); });
