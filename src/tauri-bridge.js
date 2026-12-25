// Puente con el núcleo Rust (Tauri). Expone las mismas APIs que tenía la versión Electron (preload.cjs):
// window.voiceStudio, window.voxi y window.vsComponents. Todas las operaciones van por el comando único `api`.
(() => {
  const tauri = window.__TAURI__;
  if (!tauri) { console.error('VS Voxi necesita ejecutarse dentro de su aplicación.'); return; }
  const { invoke, convertFileSrc } = tauri.core;
  const { listen } = tauri.event;

  // Los audios locales se sirven por el protocolo de recursos de Tauri.
  const toUrl = path => (typeof path === 'string' && path ? convertFileSrc(path) : null);
  function withUrls(value) {
    if (!value || typeof value !== 'object' || Array.isArray(value)) return value;
    if (typeof value.path === 'string' && !value.url) value.url = toUrl(value.path);
    if (typeof value.filePath === 'string' && value.url === undefined && /\.(png|jpe?g|webp)$/i.test(value.filePath)) value.url = toUrl(value.filePath);
    if (Array.isArray(value.files)) value.files = value.files.map(withUrls);
    if (value.audio) value.audio = withUrls(value.audio);
    if (Array.isArray(value.audios)) value.audios = value.audios.map(withUrls);
    return value;
  }
  // Audio reproducible: se lee el archivo y se entrega como blob. El reproductor de WebKit (Linux) no abre el
  // protocolo de recursos y, en todas las plataformas, un blob del mismo origen permite los FX en tiempo real.
  async function playable(url) {
    if (!url || url.startsWith('blob:')) return url;
    const response = await fetch(url);
    if (!response.ok) throw new Error('No se pudo leer el audio (' + response.status + ').');
    return URL.createObjectURL(await response.blob());
  }
  const call = (op, payload) => invoke('api', { op, payload: payload === undefined ? null : payload }).then(withUrls, error => { throw new Error(typeof error === 'string' ? error : error?.message || String(error)); });
  const subscribe = channel => callback => { let stop = null; let cancelled = false; listen(channel, event => callback(withUrls(event.payload))).then(fn => { if (cancelled) fn(); else stop = fn; }); return () => { cancelled = true; if (stop) stop(); }; };

  window.voiceStudio = Object.freeze({
    native: true,
    getInfo: () => call('app:info'),
    exportProject: data => call('project:export', data),
    exportAudio: data => call('audio:export', data),
    convertBatch: data => call('audio:batch', data),
    onBatchProgress: subscribe('audio:batchProgress'),
    exportTranscript: data => call('stt:export', data),
    openManual: () => call('help:manual'),
    openExternal: url => call('app:openExternal', url),
    getAzureCredentials: () => call('azure:environment'),
    getMcpConfig: () => call('mcp:config'),
    installMcp: target => call('mcp:install', target),
    getStatus: () => call('voice:status'),
    getSttStatus: () => call('stt:status'),
    transcribe: payload => call('stt:transcribe', payload),
    ping: () => call('voice:ping'),
    listVoices: () => call('voice:listVoices'),
    generateVoice: payload => call('voice:generate', payload),
    generateEdge: payload => call('voice:generateEdge', payload),
    listCloneProfiles: () => call('clone:listProfiles'),
    saveCloneProfile: payload => call('clone:saveProfile', payload),
    generateClone: payload => call('clone:generate', payload),
    analyzeAudio: (inputPath, options = {}) => call('audio:analyze', { input_path: inputPath, ...options }),
    renderAudio: payload => call('audio:render', payload),
    mergeAudio: payload => call('audio:merge', payload),
    convertAudio: payload => call('audio:convert', payload),
    readIdTags: inputPath => call('audio:readTags', { input_path: inputPath }),
    setZoom: level => call('app:zoom', level),
    writeIdTags: payload => call('audio:idtag', payload),
    splitAudio: payload => call('audio:split', payload),
    selectAudioFiles: options => call('audio:selectFiles', options || {}),
    selectAudioFile: options => call('audio:selectFile', options || {}),
    selectImageFile: options => call('audio:selectImageFile', options || {}),
    selectSttModel: options => call('stt:selectModel', options || {}),
    selectSttRuntime: options => call('stt:selectRuntime', options || {}),
    newProject: () => call('project:reset'),
    saveProject: data => call('project:save', data),
    listProjects: () => call('project:list'),
    openProject: filePath => call('project:open', filePath),
    deleteProject: filePath => call('project:delete', filePath),
    getProjectAudioInfo: relativePath => call('project:audioInfo', relativePath),
    revealOutput: filePath => call('voice:revealOutput', filePath),
    toUrl,
    playable
  });

  window.voxi = Object.freeze({
    status: () => call('voxi:status'),
    start: () => call('voxi:start'),
    stop: () => call('voxi:stop'),
    send: payload => call('voxi:send', payload),
    confirm: payload => call('voxi:confirm', payload),
    cancel: () => call('voxi:cancel'),
    reset: () => call('voxi:reset'),
    saveSettings: patch => call('voxi:saveSettings', patch),
    servers: () => call('voxi:servers'),
    saveServers: text => call('voxi:saveServers', text),
    importClaudeServers: text => call('voxi:importClaudeServers', text),
    speak: text => call('voxi:speak', text),
    attach: paths => call('voxi:attach', paths),
    onDrop: callback => { for (const type of ['enter', 'leave', 'drop']) listen(`tauri://drag-${type}`, event => callback(type, event.payload?.paths || [])); },
    processes: () => call('voxi:processes'),
    processSave: data => call('voxi:processSave', data),
    processDelete: id => call('voxi:processDelete', id),
    memory: () => call('voxi:memory'),
    memoryEnabled: value => call('voxi:memoryEnabled', value),
    memoryDelete: id => call('voxi:memoryDelete', id),
    memoryClear: () => call('voxi:memoryClear'),
    watch: said => call('voxi:watch', said),
    watchEnd: () => call('voxi:watchEnd'),
    learnWord: word => call('voxi:learnWord', word),
    onEvent: subscribe('voxi:event')
  });

  window.vsComponents = Object.freeze({
    status: () => call('components:status'),
    check: () => call('components:check'),
    install: ids => call('components:install', ids),
    cancel: () => call('components:cancel'),
    uninstall: id => call('components:uninstall', id),
    revealRoot: () => call('components:revealRoot'),
    onProgress: subscribe('components:progress')
  });
})();
