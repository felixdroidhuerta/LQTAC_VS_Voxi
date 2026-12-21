const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('voiceStudio', Object.freeze({
  getInfo: () => ipcRenderer.invoke('app:info'),
  exportProject: data => ipcRenderer.invoke('project:export', data),
  exportAudio: data => ipcRenderer.invoke('audio:export', data),
  convertBatch: data => ipcRenderer.invoke('audio:batch', data),
  onBatchProgress: callback => { const listener = (_event, data) => callback(data); ipcRenderer.on('audio:batchProgress', listener); return () => ipcRenderer.removeListener('audio:batchProgress', listener); },
  exportTranscript: data => ipcRenderer.invoke('stt:export', data),
  openManual: () => ipcRenderer.invoke('help:manual'),
  openExternal: url => ipcRenderer.invoke('app:openExternal', url),
  getAzureCredentials: () => ipcRenderer.invoke('azure:environment'),
  getMcpConfig: () => ipcRenderer.invoke('mcp:config'),
  installMcp: target => ipcRenderer.invoke('mcp:install', target),
  getStatus: () => ipcRenderer.invoke('voice:status'),
  getSttStatus: () => ipcRenderer.invoke('stt:status'),
  transcribe: payload => ipcRenderer.invoke('stt:transcribe', payload),
  ping: () => ipcRenderer.invoke('voice:ping'),
  listVoices: () => ipcRenderer.invoke('voice:listVoices'),
  generateVoice: payload => ipcRenderer.invoke('voice:generate', payload),
  generateEdge: payload => ipcRenderer.invoke('voice:generateEdge', payload),
  listCloneProfiles: () => ipcRenderer.invoke('clone:listProfiles'),
  saveCloneProfile: payload => ipcRenderer.invoke('clone:saveProfile', payload),
  generateClone: payload => ipcRenderer.invoke('clone:generate', payload),
  analyzeAudio: inputPath => ipcRenderer.invoke('audio:analyze', { input_path: inputPath }),
  renderAudio: payload => ipcRenderer.invoke('audio:render', payload),
  mergeAudio: payload => ipcRenderer.invoke('audio:merge', payload),
  convertAudio: payload => ipcRenderer.invoke('audio:convert', payload),
  writeIdTags: payload => ipcRenderer.invoke('audio:idtag', payload),
  splitAudio: payload => ipcRenderer.invoke('audio:split', payload),
  selectAudioFiles: options => ipcRenderer.invoke('audio:selectFiles', options),
  selectAudioFile: options => ipcRenderer.invoke('audio:selectFile', options),
  selectImageFile: options => ipcRenderer.invoke('audio:selectImageFile', options),
  selectSttModel: options => ipcRenderer.invoke('stt:selectModel', options),
  selectSttRuntime: options => ipcRenderer.invoke('stt:selectRuntime', options),
  newProject: () => ipcRenderer.invoke('project:reset'),
  saveProject: data => ipcRenderer.invoke('project:save', data),
  listProjects: () => ipcRenderer.invoke('project:list'),
  openProject: filePath => ipcRenderer.invoke('project:open', filePath),
  deleteProject: filePath => ipcRenderer.invoke('project:delete', filePath),
  getProjectAudioInfo: relativePath => ipcRenderer.invoke('project:audioInfo', relativePath),
  revealOutput: filePath => ipcRenderer.invoke('voice:revealOutput', filePath)
}));

const subscribe = channel => listener => { const fn = (_event, data) => listener(data); ipcRenderer.on(channel, fn); return () => ipcRenderer.removeListener(channel, fn); };

contextBridge.exposeInMainWorld('voxi', Object.freeze({
  status: () => ipcRenderer.invoke('voxi:status'),
  start: () => ipcRenderer.invoke('voxi:start'),
  stop: () => ipcRenderer.invoke('voxi:stop'),
  send: payload => ipcRenderer.invoke('voxi:send', payload),
  confirm: payload => ipcRenderer.invoke('voxi:confirm', payload),
  reset: () => ipcRenderer.invoke('voxi:reset'),
  saveSettings: patch => ipcRenderer.invoke('voxi:saveSettings', patch),
  servers: () => ipcRenderer.invoke('voxi:servers'),
  saveServers: text => ipcRenderer.invoke('voxi:saveServers', text),
  importClaudeServers: text => ipcRenderer.invoke('voxi:importClaudeServers', text),
  speak: text => ipcRenderer.invoke('voxi:speak', text),
  onEvent: subscribe('voxi:event')
}));

contextBridge.exposeInMainWorld('vsComponents', Object.freeze({
  status: () => ipcRenderer.invoke('components:status'),
  check: () => ipcRenderer.invoke('components:check'),
  install: ids => ipcRenderer.invoke('components:install', ids),
  cancel: () => ipcRenderer.invoke('components:cancel'),
  uninstall: id => ipcRenderer.invoke('components:uninstall', id),
  revealRoot: () => ipcRenderer.invoke('components:revealRoot'),
  onProgress: subscribe('components:progress')
}));
