const $ = selector => document.querySelector(selector);
const $$ = selector => [...document.querySelectorAll(selector)];
const statusMessage = $('#status-message');
const runtimeLabel = $('#runtime-label');
const connectionLabel = $('#connection-label');
const generationState = $('#generation-state');
const audioPlayer = $('#audio-player');
const projectPathLabel = $('#project-path');
const waveformCanvas = $('#waveform-canvas');
const previewCanvas = $('#preview-waveform-canvas');

let currentProject = null;
let currentScreen = 'generation';
let currentProjectFilePath = null;
let currentAudioPath = null;
document.querySelector('#stt-show-times').addEventListener('change', event => {
  const field = document.querySelector('#stt-output');
  field.value = field.value.split('\n').map((line, index) => {
    const plain = line.replace(/^\[\d{2}:\d{2}:\d{2}\] /, '');
    const segment = (window.sttSegments || [])[index];
    return event.target.checked && segment ? '[' + segment.time + '] ' + plain : plain;
  }).join('\n');
});
let waveformPeaks = [];
let waveformChannels = [];
let waveformDuration = 0;
let selectionStart = null;
let selectionEnd = null;
let cursorSeconds = 0;
let cutSegments = [];
let splitPoints = [];
let editorMode = 'cursor';
let dragStart = null;
let fusionFiles = [];
let conversionFile = null;
let batchInputs = [];
let batchStates = [];
let batchFolder = null;
const engineDefinitions = {
  edge: { label: 'Edge TTS', note: 'Motor online de Microsoft. Filtra y carga el catálogo de voces disponible.', fields: () => `<label class="wide">Filtro de idioma<input id="engine-locale" value="es-ES" placeholder="es-ES"></label><label class="wide">Voz<select id="engine-voice"><option value="es-ES-ElviraNeural">es-ES-ElviraNeural</option></select></label>` },
  azure: { label: 'Azure Speech', note: 'Usa tu recurso de Azure Speech. También admite SPEECH_KEY y SPEECH_REGION del entorno.', fields: () => `<label>Clave de Speech<input id="engine-key" type="password"></label><label>Región<input id="engine-region" placeholder="westeurope"></label><label class="wide">Voz<input id="engine-voice" value="es-ES-ElviraNeural"></label><div class="azure-links wide"><button type="button" class="primary-button" data-external-url="https://portal.azure.com/#create/Microsoft.CognitiveServicesSpeechServices">Abrir portal: crear Speech y obtener clave</button><button type="button" class="secondary-button" data-external-url="https://learn.microsoft.com/azure/ai-services/speech-service/overview">Abrir guía oficial de Azure Speech</button><button type="button" class="secondary-button" id="azure-load-environment">Cargar credenciales del entorno</button></div>` },
  qwen: { label: 'Qwen TTS', note: 'Motor local. La primera carga del modelo puede tardar. Sus voces no son nativas de español (serena, vivian, uncle_fu, dylan y eric son chinas; ryan y aiden, inglesas; ono_anna, japonesa; sohee, coreana) y se nota el acento. Para un español natural usa Edge o clona una voz española.', fields: () => `<label>Voz<select id="engine-voice">${['serena','ryan','dylan','aiden','eric','ono_anna','sohee','uncle_fu','vivian'].map(v => `<option>${v}</option>`).join('')}</select></label><label>Idioma<select id="engine-language">${['Auto','Spanish','English','Portuguese','French','Italian','German','Chinese','Japanese','Korean','Russian'].map(v => `<option>${v}</option>`).join('')}</select></label><label class="wide">Modelo<input id="engine-model" value="Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice"></label><label class="wide">Instrucción de estilo<input id="engine-instruct" placeholder="Ej.: voz cálida, íntima y cercana"></label>` },
  melo: { label: 'MeloTTS', note: 'Motor local gratuito. La primera ejecución puede preparar o descargar el modelo.', fields: () => `<label>Idioma<select id="engine-language">${['Español','English','Français','中文','日本語','한국어'].map(v => `<option>${v}</option>`).join('')}</select></label><label>Voz<input id="engine-voice" value="ES"></label><label class="wide">Velocidad del modelo<select id="engine-speed">${['0.75','0.9','1.0','1.1','1.25','1.5'].map(v => `<option>${v}</option>`).join('')}</select></label>` },
  matxa: { label: 'Matxa alVoCat CA', note: 'Motor online experimental para catalán. Máximo 500 caracteres.', fields: () => `<label>Acento<select id="engine-accent">${['balear','central','nord-occidental','valencia'].map(v => `<option>${v}</option>`).join('')}</select></label><label>Voz<select id="engine-voice"></select></label><label>Temperatura<input id="engine-temperature" type="number" min="0.1" max="0.8" step="0.01" value="0.20"></label><label>Ritmo del modelo<input id="engine-length" type="number" min="0.8" max="1.1" step="0.01" value="0.89"></label>` }
};
const matxaVoices = { balear:['quim','olga'], central:['grau','elia'], 'nord-occidental':['pere','emma'], valencia:['lluc','gina'] };
function updateMatxaVoices() { const accent = $('#engine-accent')?.value; const voice = $('#engine-voice'); if (!accent || !voice) return; voice.replaceChildren(...matxaVoices[accent].map(value => new Option(value, value))); }
function renderEngineFields() { const engine = engineDefinitions[$('#engine').value]; const host = $('#engine-fields'); host.className = 'engine-fields-grid'; host.innerHTML = engine.fields() + `<p class="engine-note">${engine.note}</p>`; $('#prepare-generation').textContent = `Generar audio ${engine.label}`; $('#load-voices').hidden = $('#engine').value !== 'edge'; $('#engine-accent')?.addEventListener('change', updateMatxaVoices); $$('[data-external-url]').forEach(button => button.addEventListener('click', () => window.voiceStudio.openExternal(button.dataset.externalUrl).catch(error => setStatus(error.message)))); $('#azure-load-environment')?.addEventListener('click', async () => { try { const credentials = await window.voiceStudio.getAzureCredentials(); $('#engine-key').value = credentials.key || ''; $('#engine-region').value = credentials.region || ''; $('#engine-voice').value = credentials.voice || 'es-ES-ElviraNeural'; setStatus(credentials.key && credentials.region ? 'Credenciales de Azure cargadas desde el entorno.' : 'No se encontraron SPEECH_KEY y SPEECH_REGION en el entorno.'); } catch (error) { setStatus(error.message); } }); updateMatxaVoices(); generationState.textContent = `${engine.label} seleccionado`; }
function showBatchSelection() {
  const container = $('#conversion-file'); container.replaceChildren();
  const heading = document.createElement('strong');
  heading.className = 'conversion-folder';
  heading.textContent = batchFolder ? 'Carpeta: ' + batchFolder.split(/[\\/]/).filter(Boolean).pop() : 'Archivos seleccionados';
  if (batchFolder) heading.title = batchFolder;
  container.append(heading);
  if (batchFolder) { const location = document.createElement('div'); location.className = 'conversion-location'; location.textContent = batchFolder; container.append(location); }
  const count = document.createElement('div'); count.textContent = batchInputs.length + ' archivo(s)'; container.append(count);
  const list = document.createElement('ol'); list.className = 'conversion-files';
  batchInputs.forEach((file, index) => {
    const row = document.createElement('li');
    const name = document.createElement('span'); name.className = 'conversion-filename'; name.textContent = file.split(/[\\/]/).pop(); name.title = file;
    const state = document.createElement('span'); state.className = 'conversion-state'; state.textContent = batchStates[index] || 'Pendiente';
    row.append(name, state); list.append(row);
  });
  container.append(list);
}
window.voiceStudio.onBatchProgress(data => {
  batchStates[data.index] = data.state === 'done' ? 'Convertido' : data.state === 'error' ? 'Error: ' + data.error : 'Convirtiendo…';
  showBatchSelection();
  setStatus(`${data.index + 1}/${data.total}: ${data.input} · ${batchStates[data.index]}`);
});
$('#conversion-select').addEventListener('click', () => { batchInputs = []; batchStates = []; batchFolder = null; });
$('#conversion-run').addEventListener('click', async event => {
  if (!batchInputs.length) return;
  event.stopImmediatePropagation();
  const button = $('#conversion-run'); button.disabled = true;
  batchStates = []; showBatchSelection();
  try {
    setStatus('Elige la carpeta de salida para iniciar la conversión.');
    const result = await window.voiceStudio.convertBatch({inputs:batchInputs, profile:$('#conversion-format').value});
    setStatus(result.canceled ? 'Conversión cancelada. No se inició el lote.' : `${result.count}/${result.total} convertidos. Destino: ${result.directory}`);
  } catch(error) { setStatus('Error de conversión: ' + error.message); }
  finally { button.disabled = false; }
}, true);
$('#export-project-top').addEventListener('click', async () => {
  try {
    const result = await window.voiceStudio.exportProject(currentProject || projectTemplate());
    if (!result.canceled) setStatus('Proyecto exportado con sus audios: ' + result.filePath);
  } catch (error) { setStatus('Error al exportar proyecto: ' + error.message); }
});
const batchActions = document.createElement('div');
batchActions.className = 'transcript-toolbar';
$('#conversion-select').after(batchActions);
for (const [label, folder] of [['Seleccionar varios archivos', false], ['Seleccionar carpeta y subcarpetas', true]]) {
  const button = document.createElement('button'); button.className = 'secondary-button'; button.textContent = label;
  button.addEventListener('click', async () => {
    button.disabled = true;
    try {
      const result = await window.voiceStudio.convertBatch({ folder, selectOnly:true });
      if (!result.canceled) { batchInputs = result.inputs; batchFolder = result.folder; batchStates = []; conversionFile = null; showBatchSelection(); setStatus('Selección preparada. Elige formato y pulsa Convertir audio para continuar.'); }
    } catch (error) { setStatus('Error de conversión: ' + error.message); }
    finally { button.disabled = false; }
  });
  batchActions.append(button);
}
let idtagFile = null;
let idtagCoverFile = null;
let cloneSampleFile = null;
let cloneProfiles = [];
let sttAudioFile = null;
let audioContext = null;
let mediaSourceNode = null;
let liveFxNodes = [];
const EQ_BANDS = [
  { key: 'eq_60', id: 'eq-band-60', frequency: 60 },
  { key: 'eq_170', id: 'eq-band-170', frequency: 170 },
  { key: 'eq_310', id: 'eq-band-310', frequency: 310 },
  { key: 'eq_600', id: 'eq-band-600', frequency: 600 },
  { key: 'eq_1000', id: 'eq-band-1000', frequency: 1000 },
  { key: 'eq_3000', id: 'eq-band-3000', frequency: 3000 },
  { key: 'eq_6000', id: 'eq-band-6000', frequency: 6000 },
  { key: 'eq_12000', id: 'eq-band-12000', frequency: 12000 }
];

function projectTemplate(name = 'mi_proyecto') {
  const now = new Date().toISOString().slice(0, 19).replace('T', ' ');
  return { app: 'VS Voxi', project_format: 'tacvs', format_version: 1, app_version: 'VS Voxi 2.0.0', project_name: name, created_at: now, updated_at: now, creation: { system: '—', voice: '—' }, active_take_id: null, takes: [], notes: 'Proyecto de VS Voxi (Voice Studio by LQTAC).' };
}
function setStatus(message) { statusMessage.textContent = message; }
function updateProjectLabel(filePath = '') { currentProjectFilePath = filePath || null; projectPathLabel.textContent = filePath ? `Proyecto: ${filePath}` : 'Proyecto nuevo sin guardar'; }
let projectModalResolve = null;
function closeProjectModal(result) { $('#project-modal').hidden = true; const resolve = projectModalResolve; projectModalResolve = null; if (resolve) resolve(result); }
function setProjectModalMessage(message, boldWord = '') { const node = $('#project-modal-message'); node.replaceChildren(); if (!boldWord) { node.textContent = message; return; } const parts = String(message).split(boldWord); parts.forEach((part, index) => { if (index) { const strong = document.createElement('strong'); strong.textContent = boldWord; node.appendChild(strong); } node.appendChild(document.createTextNode(part)); }); }
function openProjectModal({ title, message, boldWord = '', showName = false, showCancel = showName, confirmText = 'Aceptar', cancelText = 'Cancelar', kind = 'info', defaultName = '' }) { const modal = $('#project-modal'); const box = $('.project-modal'); $('#project-modal-title').textContent = title; setProjectModalMessage(message, boldWord); $('#project-modal-confirm').textContent = confirmText; $('#project-modal-cancel').textContent = cancelText; $('#project-modal-cancel').hidden = !showCancel; $('#project-modal-name-label').hidden = !showName; $('#project-modal-name').value = defaultName; $('#project-modal-icon').textContent = kind === 'success' ? '✓' : kind === 'error' ? '!' : 'i'; box.classList.toggle('success', kind === 'success'); box.classList.toggle('error', kind === 'error'); box.classList.remove('invalid'); modal.hidden = false; if (showName) requestAnimationFrame(() => $('#project-modal-name').focus()); projectModalResolve?.(null); return new Promise(resolve => { projectModalResolve = resolve; }); }
function formatTime(seconds) { const value = Math.max(0, Number(seconds) || 0); const minutes = Math.floor(value / 60); return `${String(minutes).padStart(2, '0')}:${(value - minutes * 60).toFixed(3).padStart(6, '0')}`; }
function signed(value, suffix = '') { const number = Number(value) || 0; return `${number >= 0 ? '+' : ''}${number}${suffix}`; }
function setRangeOutput(id, value, suffix = '') { const node = $(`#${id}`); if (node) node.textContent = signed(value, suffix); }

function updateSelectionInfo() {
  if (selectionStart === null || selectionEnd === null || !waveformDuration) $('#selection-info').textContent = 'Sin selección';
  else $('#selection-info').textContent = `Selección: ${formatTime(Math.min(selectionStart, selectionEnd))} → ${formatTime(Math.max(selectionStart, selectionEnd))}`;
  $('#cursor-info').textContent = `Cursor: ${formatTime(cursorSeconds)}`;
  $('#cuts-info').textContent = cutSegments.length ? `${cutSegments.length} recorte(s) sin aplicar` : 'Sin recortes';
}

function drawWaveform(canvas, compact = false) {
  if (!canvas) return;
  const width = Math.max(compact ? 260 : 320, canvas.clientWidth || (compact ? 480 : 900));
  const height = compact ? 126 : 220;
  const ctx = canvas.getContext('2d');
  canvas.width = width; canvas.height = height;
  ctx.clearRect(0, 0, width, height); ctx.fillStyle = '#0d0a19'; ctx.fillRect(0, 0, width, height);
  ctx.strokeStyle = '#211a36'; ctx.lineWidth = 1;
  for (let row = 1; row < 4; row++) { const y = (height / 4) * row; ctx.beginPath(); ctx.moveTo(0, y); ctx.lineTo(width, y); ctx.stroke(); }
  if (!waveformPeaks.length || !waveformDuration) { if (!compact) { ctx.fillStyle = '#7f7499'; ctx.font = '13px Segoe UI'; ctx.textAlign = 'center'; ctx.fillText('Genera o abre un audio para ver la onda real', width / 2, height / 2); } return; }
  const toX = seconds => Math.max(0, Math.min(width, (seconds / waveformDuration) * width));
  for (const [start, end] of cutSegments) { ctx.fillStyle = 'rgba(239, 68, 68, .27)'; ctx.fillRect(toX(start), 0, Math.max(2, toX(end) - toX(start)), height); }
  if (selectionStart !== null && selectionEnd !== null) { const left = toX(Math.min(selectionStart, selectionEnd)); const right = toX(Math.max(selectionStart, selectionEnd)); ctx.fillStyle = 'rgba(139, 92, 246, .27)'; ctx.fillRect(left, 0, Math.max(2, right - left), height); }
  const { fade_in, fade_out } = levelConfig();
  if (fade_in || fade_out) { ctx.strokeStyle = '#34d399'; ctx.lineWidth = 1.5; ctx.beginPath(); for (let x = 0; x <= width; x += 2) { const y = (height / 2) * (1 - .92 * fadeLevel(x / width * waveformDuration, { fade_in, fade_out })); if (x) ctx.lineTo(x, y); else ctx.moveTo(x, y); } ctx.stroke(); }
  for (const point of splitPoints) { const x = toX(point); ctx.strokeStyle = '#facc15'; ctx.setLineDash([4, 4]); ctx.beginPath(); ctx.moveTo(x, 0); ctx.lineTo(x, height); ctx.stroke(); ctx.setLineDash([]); }
  // Con canales distintos se dibuja una onda por canal: izquierdo arriba y derecho abajo.
  const lanes = waveformChannels.length === 2 ? waveformChannels : [waveformPeaks]; const lane = height / lanes.length;
  lanes.forEach((peaks, row) => {
    const middle = lane * (row + .5); const step = width / Math.max(1, peaks.length - 1);
    ctx.strokeStyle = row ? '#7dd3fc' : compact ? '#c9adff' : '#b794ff'; ctx.lineWidth = compact ? 1 : 1.2; ctx.beginPath();
    peaks.forEach((peak, index) => { const x = index * step; const amp = Math.max(compact ? 1.5 : 2, peak * lane * .42); ctx.moveTo(x, middle - amp); ctx.lineTo(x, middle + amp); }); ctx.stroke();
    if (lanes.length === 2) { ctx.fillStyle = '#cfc4e8'; ctx.font = '11px Segoe UI'; ctx.textAlign = 'left'; ctx.fillText(compact ? 'ID'[row] : ['Izquierdo', 'Derecho'][row], 6, lane * row + 14); }
  });
  if (lanes.length === 2) { ctx.strokeStyle = '#3b2f5e'; ctx.lineWidth = 1; ctx.beginPath(); ctx.moveTo(0, lane); ctx.lineTo(width, lane); ctx.stroke(); }
  const cursorX = toX(cursorSeconds); ctx.strokeStyle = '#fff7e6'; ctx.lineWidth = 1.5; ctx.beginPath(); ctx.moveTo(cursorX, 0); ctx.lineTo(cursorX, height); ctx.stroke();
  if (!compact) { updateSelectionInfo(); updateSplitButtons(); }
}
function redrawWaveforms() { drawWaveform(waveformCanvas); drawWaveform(previewCanvas, true); }
function resetEditor() { waveformPeaks = []; waveformChannels = []; waveformDuration = 0; selectionStart = null; selectionEnd = null; cursorSeconds = 0; cutSegments = []; splitPoints = []; currentAudioPath = null; audioPlayer.pause(); audioPlayer.removeAttribute('src'); audioPlayer.load(); audioPlayer.classList.remove('ready'); $('#reveal-output').disabled = true; $('#waveform-info').textContent = 'Sin audio cargado'; $('#preview-wave-info').textContent = 'Sin audio'; $('#preview-wave-wrap').classList.remove('ready'); $('#preview-empty').style.display = ''; $('#active-audio-bar').classList.remove('ready'); $('#active-audio-name').textContent = 'Genera o abre un audio para comenzar'; redrawWaveforms(); updateSelectionInfo(); }

async function loadAudioInEditor(filePath, url, label = 'Audio cargado') {
  currentAudioPath = filePath; if (audioPlayer.dataset.blob) URL.revokeObjectURL(audioPlayer.dataset.blob); const playableUrl = await window.voiceStudio.playable(url); audioPlayer.dataset.blob = playableUrl.startsWith('blob:') ? playableUrl : ''; audioPlayer.src = playableUrl; audioPlayer.classList.add('ready'); $('#active-audio-bar').classList.add('ready'); $('#active-audio-name').textContent = `${label} · ${filePath}`; $('#reveal-output').disabled = false;
  const analysis = await window.voiceStudio.analyzeAudio(filePath);
  waveformPeaks = analysis.peaks || []; waveformChannels = analysis.channels || []; waveformDuration = Number(analysis.duration) || 0; cursorSeconds = 0; selectionStart = null; selectionEnd = null; splitPoints = []; cutSegments = []; silenceMarks = null; measuredLoudness = null; playUntil = null; if ($('[data-editor-panel="levels"]').classList.contains('active')) measureLoudness(); else showLoudness();
  $('#waveform-info').textContent = `${formatTime(waveformDuration)} · ${waveformPeaks.length} puntos${waveformChannels.length === 2 ? ' · 2 canales' : ''}`; $('#preview-wave-info').textContent = `${formatTime(waveformDuration)} · onda real`; $('#preview-wave-wrap').classList.add('ready'); $('#preview-empty').style.display = 'none'; generationState.textContent = label; redrawWaveforms();
  idtagFile = ''; idtagLoadedPath = null; if ($('[data-editor-panel="idtag"]').classList.contains('active')) loadIdTags();
}
function addAudioTake(result, metadata = {}) { if (!currentProject) currentProject = projectTemplate('mi_proyecto'); const now = new Date().toISOString().slice(0, 19).replace('T', ' '); const index = 1 + Math.max(0, ...currentProject.takes.map(item => Number(String(item.id).replace(/\D/g, '')) || 0)); const take = { id: `take_${String(index).padStart(3, '0')}`, index, name: metadata.name || `Toma ${index}`, created_at: now, updated_at: now, _source_path: result.path, cuts: metadata.cuts || [], fx: metadata.fx || {}, tts: metadata.tts || { mode: 'Editor de audio', text: '' } }; currentProject.takes.push(take); currentProject.active_take_id = take.id; renderTakes(); return take; }
function registerGeneratedTake(result) { const text = $('#voice-text').value.trim(); const engine = engineDefinitions[$('#engine').value]; const voice = $('#engine-voice')?.value || ''; addAudioTake(result, { name: text.slice(0, 38) || 'Toma generada', tts: { mode: engine.label, text, voice, rate: signed($('#motor-rate').value, '%'), pitch: signed($('#motor-pitch').value, 'Hz'), volume: signed($('#motor-volume').value, '%') } }); currentProject.creation = { system: engine.label, voice }; }
function currentEqBands() { return Object.fromEntries(EQ_BANDS.map(band => [band.key, Number($(`#${band.id}`).value) || 0])); }
function updateEqOutputs() { const values = currentEqBands(); const total = Object.values(values).reduce((sum, value) => sum + value, 0); EQ_BANDS.forEach(band => { const output = $(`#${band.id}-value`); if (output) output.textContent = `${signed(values[band.key], ' dB')}`; }); const average = Math.round((total / EQ_BANDS.length) * 10) / 10; $('#eq-summary').textContent = `EQ ${signed(average, ' dB')}`; $('#eq-footer').textContent = `EQ ${signed(average, ' dB')}`; }
function currentFxConfig() { const eqBands = currentEqBands(); return { intensity: Number($('#fx-intensity').value), echo_delay: Number($('#fx-echo-delay').value), bits: Number($('#fx-bits').value), metal: Number($('#fx-metal').value), radio_enabled: $('#fx-radio-enabled').checked, echo_enabled: $('#fx-echo-enabled').checked, robot_enabled: $('#fx-robot-enabled').checked, crusher_enabled: $('#fx-crusher-enabled').checked, eq_enabled: $('#fx-eq-enabled').checked, eq_bands: eqBands, eq_low: eqBands.eq_60, eq_mid: eqBands.eq_1000, eq_high: eqBands.eq_6000 }; }
function rememberLiveFxNode(node) { liveFxNodes.push(node); return node; }
// Misma escala que al guardar: `bits` incluye el signo. `amount` es la mezcla del efecto.
function crusherCurve(bits, amount) { const size = 4096; const curve = new Float32Array(size); const levels = 2 ** (Math.max(3, Math.min(16, Math.round(bits))) - 1); const mix = Math.max(0, Math.min(1, amount)); for (let index = 0; index < size; index++) { const sample = (index * 2) / (size - 1) - 1; const crushed = Math.round(sample * levels) / levels; curve[index] = sample * (1 - mix) + crushed * mix; } return curve; }
// ---------- fundidos, volumen igualado y silencios ----------
let measuredLoudness = null; // LUFS del audio abierto, cuando ya se ha medido.
let silenceMarks = null; // Recortes puestos por «Marcar los silencios», con sus opciones.
let endGain = null; // Volumen igualado y fundidos al escuchar en tiempo real.
function levelConfig() { const target = $('#level-target').value; return { fade_in: Number($('#fade-in').value), fade_out: Number($('#fade-out').value), lufs: target ? Number(target) : null, level: $('#level-even').checked }; }
/// Todo lo que hay puesto en el editor, para aplicarlo o exportarlo.
function editPayload() {
  // Si los silencios marcados siguen todos, se dice qué se buscó y no solo dónde estaban: así Voxi puede aprenderlo.
  const same = (a, b) => a[0] === b[0] && a[1] === b[1];
  const whole = silenceMarks && silenceMarks.cuts.every(mark => cutSegments.some(cut => same(cut, mark)));
  return { input_path: currentAudioPath, duration: waveformDuration, cuts: whole ? cutSegments.filter(cut => !silenceMarks.cuts.some(mark => same(cut, mark))) : cutSegments.slice(), silence: whole ? silenceMarks.options : null, volume: Number($('#edit-volume').value), effect: $('#effect-preset').value, fx: currentFxConfig(), ...levelConfig() };
}
/// Lo mismo que `fades` en src-tauri/src/audio.rs, contando los segundos sin los recortes.
function fadeLevel(now, { fade_in, fade_out }) {
  const removed = until => cutSegments.reduce((sum, [start, end]) => sum + Math.max(0, Math.min(end, until) - start), 0);
  const length = waveformDuration - removed(waveformDuration), at = now - removed(now);
  return Math.max(0, Math.min(1, fade_in ? at / Math.min(fade_in, length) : 1, fade_out ? (length - at) / Math.min(fade_out, length) : 1));
}
function followLevels() {
  if (!endGain) return;
  const config = levelConfig(); const target = config.lufs ?? (config.level ? -16 : null);
  const gain = target !== null && measuredLoudness !== null ? 10 ** ((target - measuredLoudness) / 20) : 1;
  endGain.gain.value = Math.min(100, gain) * fadeLevel(audioPlayer.currentTime || 0, config);
}
function showLoudness() {
  const { lufs, level } = levelConfig(); const text = value => value.toLocaleString('es-ES', { maximumFractionDigits: 1 }).replace('-', '−'); const target = lufs ?? (level ? -16 : null);
  $('#level-now').textContent = measuredLoudness === null ? 'Volumen sin medir.' : `Ahora está a ${text(measuredLoudness)} LUFS${target === null ? '.' : `: ${Math.abs(target - measuredLoudness) < .5 ? 'ya está bien' : `${target > measuredLoudness ? 'subirá' : 'bajará'} ${text(Math.abs(target - measuredLoudness))} dB`}.`}`;
}
async function measureLoudness() {
  const path = currentAudioPath; if (!path || measuredLoudness !== null) { showLoudness(); return; }
  $('#level-now').textContent = 'Midiendo el volumen…';
  try { const { loudness } = await window.voiceStudio.analyzeAudio(path, { loudness: true, peaks: false }); if (path !== currentAudioPath) return; measuredLoudness = typeof loudness === 'number' ? loudness : null; showLoudness(); if (measuredLoudness === null) $('#level-now').textContent = 'Este audio es todo silencio.'; followLevels(); }
  catch (error) { $('#level-now').textContent = `No se pudo medir: ${error.message}`; }
}
async function markSilences() {
  if (!currentAudioPath) return setStatus('Genera o abre un audio antes de buscar silencios.');
  const button = $('#silence-find'); button.disabled = true; setStatus('Buscando silencios…');
  try {
    const options = { where: $('#silence-where').value, min: Number($('#silence-min').value) || .5, keep: $('#silence-keep').value === '' ? .25 : Number($('#silence-keep').value) };
    const path = currentAudioPath; const { silences } = await window.voiceStudio.analyzeAudio(path, { silence: options, peaks: false }); if (path !== currentAudioPath) return;
    // Al buscar otra vez se quitan los que marcó la búsqueda anterior.
    if (silenceMarks) cutSegments = cutSegments.filter(cut => !silenceMarks.cuts.includes(cut));
    silenceMarks = silences.length ? { options, cuts: silences } : null;
    cutSegments = [...cutSegments, ...silences].sort((a, b) => a[0] - b[0]); redrawWaveforms();
    const seconds = silences.reduce((sum, [start, end]) => sum + end - start, 0).toLocaleString('es-ES', { maximumFractionDigits: 1 });
    setStatus(silences.length ? `${silences.length === 1 ? 'Un silencio marcado' : `${silences.length} silencios marcados`} en rojo (${seconds} s). Escúchalo y pulsa «Aplicar edición» para quitarlos.` : 'No he encontrado silencios con esos ajustes.');
  } catch (error) { setStatus(error.message); } finally { button.disabled = false; }
}
function wireLevels() {
  for (const id of ['fade-in', 'fade-out']) $(`#${id}`).addEventListener('input', event => { const seconds = Number(event.target.value); $(`#${id}-value`).textContent = seconds ? `${seconds.toLocaleString('es-ES')} s` : 'Sin fundido'; followLevels(); redrawWaveforms(); });
  for (const id of ['level-target', 'level-even']) $(`#${id}`).addEventListener('change', () => { measureLoudness(); followLevels(); });
  $('#silence-find').addEventListener('click', markSilences);
  $('[data-editor-tab="levels"]').addEventListener('click', measureLoudness);
  $('#fusion-mode').addEventListener('change', event => { $('#fusion-cross-row').hidden = event.target.value !== 'concat'; });
}
function resetLevels() { for (const id of ['fade-in', 'fade-out']) { $(`#${id}`).value = 0; $(`#${id}-value`).textContent = 'Sin fundido'; } $('#level-target').value = ''; $('#level-even').checked = false; }
function releaseLiveFxGraph() { endGain = null; if (mediaSourceNode) { try { mediaSourceNode.disconnect(); } catch (_) {} } liveFxNodes.forEach(node => { try { node.stop?.(); node.disconnect(); } catch (_) {} }); liveFxNodes = []; }
function rebuildLiveFx() {
  if (!mediaSourceNode || !audioContext) return;
  releaseLiveFxGraph();
  const enabled = $('#live-fx-enabled').checked;
  const toggle = $('.live-fx-toggle'); const status = $('#live-fx-status'); toggle.classList.toggle('off', !enabled); status.textContent = enabled ? 'ACTIVO' : 'APAGADO'; status.style.color = enabled ? 'var(--green)' : 'var(--muted)';
  if (!enabled) { mediaSourceNode.connect(audioContext.destination); return; }
  const config = currentFxConfig(); const preset = $('#effect-preset').value; const active = (key, presetName) => config[key] || preset === presetName;
  let tail = mediaSourceNode;
  const append = node => { tail.connect(node); tail = rememberLiveFxNode(node); };
  const gain = audioContext.createGain(); gain.gain.value = Math.max(0, 1 + Number($('#edit-volume').value) / 100); append(gain);
  // Mismos efectos y valores que `effect_filters` en src-tauri/src/audio.rs, para que lo que se oye sea lo que se guarda.
  const intensity = Math.max(0, Math.min(1.5, config.intensity / 100));
  const filter = (type, frequency, q, value = 0) => { const node = audioContext.createBiquadFilter(); node.type = type; node.frequency.value = frequency; node.Q.value = q; node.gain.value = value; append(node); };
  // Suma al sonido directo una copia retrasada.
  const echo = (seconds, wetLevel, feedbackLevel) => { const input = tail; const sum = rememberLiveFxNode(audioContext.createGain()); const delay = rememberLiveFxNode(audioContext.createDelay(2)); const wet = rememberLiveFxNode(audioContext.createGain()); delay.delayTime.value = seconds; wet.gain.value = wetLevel; input.connect(sum); input.connect(delay); delay.connect(wet); wet.connect(sum); if (feedbackLevel) { const feedback = rememberLiveFxNode(audioContext.createGain()); feedback.gain.value = feedbackLevel; delay.connect(feedback); feedback.connect(delay); } tail = sum; };
  if (active('radio_enabled', 'radio')) {
    // En Web Audio, la Q de los filtros de paso se da en dB: -3 equivale a 0,707.
    for (let n = 0; n < 2; n++) filter('highpass', Math.max(120, 200 + 250 * intensity), -3);
    for (let n = 0; n < 2; n++) filter('lowpass', 3700 - 900 * intensity, -3);
    filter('peaking', 1700, 1, 7 * intensity);
    const compressor = audioContext.createDynamicsCompressor(); compressor.threshold.value = -18; compressor.ratio.value = 1 + 2 * Math.max(.1, intensity); append(compressor);
  }
  if (active('echo_enabled', 'echo')) echo(Math.max(.02, Math.min(1.6, Number(config.echo_delay) / 1000)), Math.max(.05, Math.min(.65, Number(config.intensity) / 240)), .28);
  if (active('robot_enabled', 'robot')) {
    const depth = Math.max(.1, Math.min(1, intensity)); const tremolo = audioContext.createGain(); tremolo.gain.value = 1 - depth / 2;
    const oscillator = rememberLiveFxNode(audioContext.createOscillator()); oscillator.frequency.value = 55; const swing = rememberLiveFxNode(audioContext.createGain()); swing.gain.value = depth / 2; oscillator.connect(swing); swing.connect(tremolo.gain); oscillator.start(); append(tremolo);
    echo(.012, Math.max(.05, Math.min(.9, .6 * intensity)), 0);
  }
  if (active('crusher_enabled', 'bitcrusher')) { const crusher = audioContext.createWaveShaper(); crusher.curve = crusherCurve(config.bits, Math.min(1, intensity)); append(crusher); }
  if (Math.abs(Number(config.metal)) >= .1) filter('peaking', 4200, 1, Number(config.metal));
  if (preset === 'warm') { filter('peaking', 200, .8, 6 * intensity); filter('peaking', 5000, .7, -7 * intensity); const level = audioContext.createGain(); level.gain.value = .8; append(level); }
  if (config.eq_enabled) EQ_BANDS.forEach(band => filter('peaking', band.frequency, 1, Number(config.eq_bands[band.key]) || 0));
  endGain = audioContext.createGain(); append(endGain); followLevels();
  tail.connect(audioContext.destination);
}
async function activateLiveFx() { if (!audioContext) { const AudioContextClass = window.AudioContext || window.webkitAudioContext; if (!AudioContextClass) throw new Error('Web Audio no está disponible en este runtime'); audioContext = new AudioContextClass(); mediaSourceNode = audioContext.createMediaElementSource(audioPlayer); } if (audioContext.state === 'suspended') await audioContext.resume(); rebuildLiveFx(); }
// Los recortes ya están aplicados en el audio: se guardan solo como historial (`applied_cuts`).
function registerEditedTake(result, appliedCuts, fx) { const take = addAudioTake(result, { name: 'Edición de audio', fx }); take.applied_cuts = appliedCuts; }
async function loadProjectAudio(project) {
  const active = project?.takes?.find(take => take.id === project.active_take_id);
  if (!active?.clean_audio && !active?._source_path) { resetEditor(); renderTakes(); return; }
  await openTake(active);
}
async function takeAudioPath(take) { return take._source_path || (await window.voiceStudio.getProjectAudioInfo(take.clean_audio)).path; }
async function openTake(take, label = 'Toma cargada') {
  const filePath = await takeAudioPath(take);
  await loadAudioInEditor(filePath, window.voiceStudio.toUrl(filePath), label);
  // Las ediciones de VS Voxi guardan el audio ya recortado: sus recortes no se vuelven a aplicar.
  cutSegments = Array.isArray(take.cuts) && !take.fx?.config ? take.cuts.map(cut => cut.slice()) : [];
  currentProject.active_take_id = take.id;
  redrawWaveforms(); renderTakes();
}
function renderTakes() {
  const list = $('#takes-list'); const takes = currentProject?.takes || [];
  $('#takes-panel').hidden = !takes.length;
  list.replaceChildren(...takes.map(take => {
    const row = document.createElement('div'); row.className = 'take-row'; row.classList.toggle('active', take.id === currentProject.active_take_id);
    const play = document.createElement('button'); play.type = 'button'; play.className = 'secondary-button small'; play.textContent = '▶'; play.title = 'Abrir esta toma y escucharla'; play.setAttribute('aria-label', `Escuchar ${take.name}`);
    const open = document.createElement('button'); open.type = 'button'; open.className = 'take-name'; open.textContent = take.name || take.id; open.title = 'Abrir esta toma en el editor';
    const load = async listen => { try { await openTake(take); if (listen) playFrom(0); setStatus(`Toma abierta: ${take.name}`); } catch (error) { setStatus(`No se pudo abrir la toma: ${error.message}`); } };
    play.addEventListener('click', () => load(true)); open.addEventListener('click', () => load(false));
    row.append(play, open); return row;
  }));
}

// ---------- reproducción en el editor ----------
let playUntil = null; let playFrame = 0;
function selectionRange() { return selectionStart === null || selectionEnd === null || Math.abs(selectionEnd - selectionStart) < .02 ? null : [Math.min(selectionStart, selectionEnd), Math.max(selectionStart, selectionEnd)]; }
// Se para al final de la selección o, si hay divisiones, al final de la parte en la que está el cursor.
function playLimit(start) { const range = selectionRange(); if (range && start >= range[0] - .02 && start < range[1] - .02) return range[1]; return splitPoints.find(point => point > start + .02) ?? null; }
function playFrom(start) { cursorSeconds = start; audioPlayer.currentTime = start; playUntil = playLimit(start); return audioPlayer.play().catch(error => setStatus(`No se pudo reproducir: ${error.message}`)); }
function togglePlay() {
  if (!currentAudioPath) return setStatus('No hay audio cargado.');
  if (!audioPlayer.paused) return audioPlayer.pause();
  const range = selectionRange(); let start = cursorSeconds;
  if (range && (start < range[0] - .02 || start >= range[1] - .02)) start = range[0];
  if (start >= waveformDuration - .05) start = 0;
  playFrom(start);
}
function stopPlay() { audioPlayer.pause(); playUntil = null; cursorSeconds = selectionRange()?.[0] ?? 0; audioPlayer.currentTime = cursorSeconds; redrawWaveforms(); }
function seekTo(seconds) { cursorSeconds = seconds; audioPlayer.currentTime = seconds; if (!audioPlayer.paused) playUntil = playLimit(seconds); redrawWaveforms(); }
function followPlayback() {
  if (audioPlayer.paused) return;
  const now = audioPlayer.currentTime || 0;
  const cut = cutSegments.find(([start, end]) => now >= start && now < end - .03);
  if (playUntil !== null && now >= playUntil - .005) { audioPlayer.pause(); cursorSeconds = playUntil; audioPlayer.currentTime = playUntil; playUntil = null; }
  else if (cut && cut[1] >= (playUntil ?? waveformDuration) - .03) { audioPlayer.pause(); cursorSeconds = playUntil ?? waveformDuration; audioPlayer.currentTime = cursorSeconds; playUntil = null; }
  else if (cut) { cursorSeconds = cut[1]; audioPlayer.currentTime = cut[1]; }
  else cursorSeconds = now;
  followLevels(); redrawWaveforms();
}
function playbackLoop() { cancelAnimationFrame(playFrame); followPlayback(); if (!audioPlayer.paused) playFrame = requestAnimationFrame(playbackLoop); }
function updateTransport() { const playing = !audioPlayer.paused; $('#play-toggle').textContent = playing ? '❚❚ Pausa' : '▶ Reproducir'; }
function updateSplitButtons() { $('#make-parts').hidden = !splitPoints.length; $('#clear-splits').hidden = !splitPoints.length; $('#make-parts').textContent = `Crear ${splitPoints.length + 1} partes`; }

// ---------- IDTAG ----------
const TAG_FIELDS = { title: 'title', artist: 'artist', album: 'album', album_artist: 'album-artist', genre: 'genre', date: 'date', track: 'track', comment: 'comment' };
let idtagLoadedPath = null; // Archivo cuyos datos están ahora en los campos.
async function loadIdTags() {
  const input = idtagFile || currentAudioPath;
  if (!input || input === idtagLoadedPath) return;
  idtagLoadedPath = null; idtagCoverFile = '';
  $('#idtag-file').textContent = input; $('#idtag-cover-file').textContent = 'Si no eliges otra, se conserva la carátula que tenga el archivo.';
  $('#idtag-cover-image').removeAttribute('src'); $('#idtag-cover-preview').classList.remove('has-image');
  Object.values(TAG_FIELDS).forEach(id => { $(`#tag-${id}`).value = ''; });
  try {
    const { tags } = await window.voiceStudio.readIdTags(input);
    if (input !== (idtagFile || currentAudioPath)) return;
    Object.entries(TAG_FIELDS).forEach(([key, id]) => { $(`#tag-${id}`).value = tags[key] || ''; });
    idtagLoadedPath = input;
  } catch (error) { setStatus(`No se pudieron leer los IDTAG: ${error.message}`); }
}

// ---------- zoom de la ventana ----------
const ZOOM_LEVELS = [.7, .8, .9, 1, 1.1, 1.25, 1.5, 1.75, 2];
let zoomLevel = Number(localStorage.getItem('vsvoxi-zoom')) || 1;
async function setZoom(level) { zoomLevel = level; localStorage.setItem('vsvoxi-zoom', level); $('#zoom-reset').textContent = `${Math.round(level * 100)} %`; try { await window.voiceStudio.setZoom(level); } catch (error) { setStatus(`No se pudo cambiar el zoom: ${error.message}`); } requestAnimationFrame(redrawWaveforms); }
function stepZoom(direction) { const next = direction > 0 ? ZOOM_LEVELS.find(level => level > zoomLevel + .001) : ZOOM_LEVELS.findLast(level => level < zoomLevel - .001); if (next) setZoom(next); }

async function refreshRuntime() { setStatus('Comprobando el motor…'); try { const [info, status] = await Promise.all([window.voiceStudio.getInfo(), window.voiceStudio.getStatus()]); const connected = Boolean(status.ready); runtimeLabel.textContent = connected ? 'Motor nativo listo' : 'Falta FFmpeg'; connectionLabel.textContent = connected ? 'Motor de voz conectado' : 'Revisar motor de voz'; $('#connection-dot').style.background = connected ? 'var(--green)' : '#f0b45a'; document.querySelector('.sidebar-footer .status-dot').style.background = connected ? 'var(--green)' : '#f0b45a'; $('#connection-dot').style.boxShadow = connected ? '0 0 13px rgba(85, 214, 154, .72)' : '0 0 13px rgba(240, 180, 90, .65)'; $('#source-path').textContent = info.sourceRoot; $('#settings-runtime-state').textContent = connected ? 'Conectado' : 'Pendiente'; $('#settings-source-state').textContent = info.sourceRoot || '—'; $('#settings-projects-state').textContent = info.projectsRoot || '—'; setStatus(connected ? 'Motor listo para generar y editar audio.' : 'No se encuentra FFmpeg: reinstala VS Voxi.'); } catch (error) { runtimeLabel.textContent = 'Puente no disponible'; connectionLabel.textContent = 'Error de conexión'; $('#settings-runtime-state').textContent = 'Error'; $('#settings-source-state').textContent = 'No disponible'; $('#settings-projects-state').textContent = 'No disponible'; setStatus(error.message); } }
function updateSttEngineUI() { const whisperCpp = $('#stt-engine').value === 'whispercpp'; $('#stt-runtime-label').hidden = !whisperCpp; $('#stt-select-runtime').hidden = !whisperCpp; $('#stt-model').placeholder = whisperCpp ? 'Ej.: ggml-small.bin o ruta al modelo' : 'Ej.: small o ruta a la carpeta del modelo'; $('#stt-select-model').textContent = whisperCpp ? 'Seleccionar modelo Whisper.cpp' : 'Usar modelo local de faster-whisper'; }
async function refreshSttStatus() { try { updateSttEngineUI(); const status = await window.voiceStudio.getSttStatus(); const whisper = status.whispercpp; const faster = status.faster_whisper; const selected = $('#stt-engine').value === 'whispercpp' ? whisper : faster; const message = $('#stt-engine').value === 'whispercpp' ? `Whisper.cpp: ${whisper.ready ? 'listo' : 'pendiente'} · ${whisper.models.length} modelo(s) local(es).` : `faster-whisper: ${faster.runtime_available ? 'runtime detectado' : 'runtime no instalado'} · ${faster.models.length} modelo(s) local(es).`; $('#stt-runtime-status').textContent = message; $('#stt-status').textContent = selected.ready ? 'Motor listo para transcribir.' : 'Instala el motor y modelo local para utilizarlo.'; } catch (error) { $('#stt-runtime-status').textContent = `No se pudo comprobar STT: ${error.message}`; } }
function showScreen(screen) { currentScreen = screen; $$('[data-screen-section]').forEach(section => { section.hidden = section.dataset.screenSection !== screen; }); $$('.nav-item').forEach(item => item.classList.toggle('active', item.dataset.screen === screen)); const headings = { generation: ['Generación de voz', 'Genera una voz y conserva el audio disponible para editarlo.'], clone: ['Clonador de voz', 'Crea voces clonadas localmente y envíalas directamente al editor.'], stt: ['STT / Transcripción', 'Transcribe audio con motores locales independientes de Voice Studio.'], projects: ['Proyectos', 'Abre y administra los proyectos guardados en la carpeta local del programa.'], editor: ['Editor de audio', 'Edita, mezcla, convierte y etiqueta el audio activo.'], settings: ['Configuración', 'Comprueba el motor, instala componentes y conecta el MCP.'] }; const heading = headings[screen] || headings.generation; $('#screen-title').textContent = heading[0]; $('#screen-description').textContent = heading[1]; if (screen === 'projects') refreshProjects(); if (screen === 'stt') refreshSttStatus(); if (screen === 'settings') window.refreshComponents?.(); window.voxiScreenChanged?.(screen); const frame = $('.tools-frame'); if (frame) frame.scrollTop = 0; requestAnimationFrame(redrawWaveforms); }
function formatProjectDate(value) { if (!value) return 'Sin fecha'; const date = new Date(String(value).replace(' ', 'T')); return Number.isNaN(date.getTime()) ? String(value) : date.toLocaleString('es-ES', { dateStyle: 'short', timeStyle: 'short' }); }
function projectIconButton(type, title) { const button = document.createElement('button'); button.className = `icon-button ${type === 'delete' ? 'danger' : ''}`; button.type = 'button'; button.title = title; button.setAttribute('aria-label', title); button.innerHTML = type === 'open' ? '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M14 5h5v5M19 5l-9 9M19 13v5a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1h5"/></svg>' : '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/></svg>'; return button; }
function projectCell(value) { const cell = document.createElement('div'); cell.className = 'project-cell'; const strong = document.createElement('strong'); strong.textContent = value || '—'; cell.appendChild(strong); return cell; }
function createProjectRow(project) { const row = document.createElement('div'); row.className = 'project-row'; const name = document.createElement('div'); name.className = 'project-name'; const title = document.createElement('strong'); title.textContent = project.projectName || 'Proyecto sin nombre'; const date = document.createElement('small'); date.textContent = formatProjectDate(project.updatedAt); name.append(title, date); row.appendChild(name); row.appendChild(projectCell(formatTime(project.duration || 0))); row.appendChild(projectCell(project.system)); row.appendChild(projectCell(project.voice)); const actions = document.createElement('div'); actions.className = 'project-actions'; const open = projectIconButton('open', 'Abrir proyecto'); open.addEventListener('click', () => openSavedProject(project.filePath)); const remove = projectIconButton('delete', 'Borrar proyecto'); remove.addEventListener('click', () => deleteSavedProject(project)); actions.append(open, remove); row.appendChild(actions); return row; }
async function refreshProjects() { const list = $('#projects-list'); const empty = $('#projects-empty'); if (!list || !empty) return; try { const projects = await window.voiceStudio.listProjects(); list.replaceChildren(...projects.map(createProjectRow)); empty.hidden = projects.length > 0; setStatus(projects.length ? `${projects.length} proyecto(s) local(es) encontrado(s).` : 'No hay proyectos guardados localmente.'); } catch (error) { list.replaceChildren(); empty.hidden = false; setStatus(`No se pudieron cargar los proyectos: ${error.message}`); } }
async function openSavedProject(filePath) { try { const result = await window.voiceStudio.openProject(filePath); if (result.canceled) return; projectNameTyped = false; currentProject = result.data; $('#project-name-input').value = result.data.project_name || ''; updateProjectLabel(result.filePath); await loadProjectAudio(currentProject); showScreen('editor'); setStatus(`Proyecto abierto: ${result.data.project_name || result.filePath}`); return true; } catch (error) { setStatus(`No se pudo abrir el proyecto: ${error.message}`); return false; } }
// En Tauri, window.confirm devuelve una promesa: comprobarla sin esperar daría siempre por aceptado. Se usa la ventana propia.
async function deleteSavedProject(project) { const answer = await openProjectModal({ title: 'Borrar proyecto', message: `¿Borrar el proyecto "${project.projectName}" y sus audios? No se puede deshacer.`, showCancel: true, confirmText: 'Borrar' }); if (!answer?.confirmed) { setStatus('No se ha borrado nada.'); return; } try { await window.voiceStudio.deleteProject(project.filePath); const current = currentProjectFilePath && project.filePath && String(project.filePath).toLowerCase() === String(currentProjectFilePath).toLowerCase(); if (current) { currentProject = null; resetEditor(); renderTakes(); updateProjectLabel(); } await refreshProjects(); setStatus(`Proyecto borrado: ${project.projectName}`); } catch (error) { setStatus(`No se pudo borrar el proyecto: ${error.message}`); } }
function focusEditor(tab = 'effects') { showScreen('editor'); $(`[data-editor-tab="${tab}"]`)?.click(); requestAnimationFrame(redrawWaveforms); }
function focusClone() { showScreen('clone'); }
function setEditorMode(mode) { editorMode = mode; ['cursor', 'select', 'cut'].forEach(name => $(`#${name}-tool`)?.classList.toggle('active-tool', name === mode)); waveformCanvas.style.cursor = mode === 'cursor' ? 'default' : 'crosshair'; }
function ratioAt(canvas, event) { const rect = canvas.getBoundingClientRect(); return Math.max(0, Math.min(1, (event.clientX - rect.left) / rect.width)); }

async function startNewProject() { await window.voiceStudio.newProject(); currentProject = projectTemplate(); $('#project-name-input').value = ''; projectNameTyped = false; renderTakes(); currentAudioPath = null; audioPlayer.removeAttribute('src'); audioPlayer.classList.remove('ready'); $('#reveal-output').disabled = true; updateProjectLabel(); generationState.textContent = 'Proyecto nuevo'; resetEditor(); showScreen('generation'); setStatus('Proyecto nuevo preparado. Escribe un nombre y pulsa Guardar.'); }
$('#new-project').addEventListener('click', startNewProject);
$('#project-modal-confirm').addEventListener('click', () => { const withName = !$('#project-modal-name-label').hidden; const name = withName ? $('#project-modal-name').value.trim() : ''; if (withName && !name) { $('.project-modal').classList.add('invalid'); $('#project-modal-message').textContent = 'Si no hay nombre no se guarda'; $('#project-modal-name').focus(); return; } closeProjectModal({ confirmed: true, name }); });
$('#project-modal-cancel').addEventListener('click', () => closeProjectModal({ confirmed: false }));
$('#project-modal-name').addEventListener('keydown', event => { if (event.key === 'Enter') $('#project-modal-confirm').click(); if (event.key === 'Escape') $('#project-modal-cancel').click(); });
// Escribir a mano un nombre que ya existe pregunta antes de sobrescribir, aunque sea el del proyecto abierto. Volver a guardar sin tocar el nombre, no.
let projectNameTyped = false;
$('#project-name-input').addEventListener('input', () => { projectNameTyped = true; });
async function requestProjectName() { const result = await openProjectModal({ title: 'Guardar proyecto', message: 'Si no hay nombre no se guarda', showName: true, confirmText: 'Guardar', defaultName: $('#project-name-input').value.trim() }); return result?.confirmed ? String(result.name || '').trim() : ''; }
// `name` y `quiet`: cuando lo pide Voxi, que ya sabe el nombre y cuenta el resultado en el chat. Devuelve si se ha guardado y qué decir.
async function saveCurrentProject({ name = '', quiet = false } = {}) {
  let projectName = '';
  try {
    if (!window.voiceStudio?.saveProject) { const text = 'El guardado requiere iniciar VS Voxi desde su ejecutable.'; setStatus(text); return { ok: false, text }; }
    if (!currentProject) currentProject = projectTemplate();
    const nameInput = $('#project-name-input');
    if (name && name !== nameInput.value.trim()) { nameInput.value = name; projectNameTyped = true; }
    projectName = nameInput.value.trim();
    if (!currentProjectFilePath && !projectName) { projectName = await requestProjectName(); if (!projectName) return { ok: false, text: 'Sin nombre no se guarda.' }; nameInput.value = projectName; }
    if (projectName) currentProject.project_name = projectName;
    let result = await window.voiceStudio.saveProject({ ...currentProject, __ask: projectNameTyped });
    if (result.conflict) {
      const overwrite = await openProjectModal({ title: 'Proyecto ya existente', message: `Ya existe un proyecto llamado ${projectName}.\n¿Seguro que lo quieres sobreescribir?`, boldWord: 'sobreescribir', showCancel: true, confirmText: 'Sobreescribir', cancelText: 'Cancelar' });
      if (!overwrite?.confirmed) { setStatus('Guardado cancelado.'); return { ok: false, text: 'Guardado cancelado.' }; }
      result = await window.voiceStudio.saveProject({ ...currentProject, __overwrite: true });
    }
    if (result.canceled) return { ok: false, text: 'Guardado cancelado.' };
    projectNameTyped = false; currentProject = result.data;
    projectName = currentProject.project_name || projectName; nameInput.value = projectName;
    updateProjectLabel(result.filePath); await refreshProjects(); renderTakes();
    const lost = result.skipped?.length ? ` No se han incluido estas tomas porque su audio ya no existe: ${result.skipped.join(', ')}.` : '';
    setStatus(`Proyecto guardado localmente: ${result.filePath}`);
    if (!quiet) await openProjectModal({ title: 'Guardado correcto', message: `Proyecto ${projectName} guardado en ${result.filePath}.${lost}`, confirmText: 'Aceptar', kind: 'success' });
    return { ok: true, text: `Proyecto «${projectName}» guardado.${lost}` };
  } catch (error) {
    const detail = error?.message || String(error);
    setStatus(`No se pudo guardar el proyecto: ${detail}`);
    if (!quiet) await openProjectModal({ title: 'Error al guardar', message: `El proyecto ${projectName || 'sin nombre'} ha generado el error ${detail} al guardar.`, confirmText: 'Aceptar', kind: 'error' });
    return { ok: false, text: `No se pudo guardar el proyecto: ${detail}` };
  }
}
$('#save-project').addEventListener('click', () => saveCurrentProject());
$('#open-project').addEventListener('click', () => showScreen('projects'));
$('#reveal-output').addEventListener('click', () => { if (currentAudioPath) window.voiceStudio.revealOutput(currentAudioPath).catch(error => setStatus(error.message)); });
$('#check-runtime').addEventListener('click', refreshRuntime);
$('#settings-check-runtime').addEventListener('click', refreshRuntime);
$('#settings-open-generation').addEventListener('click', () => showScreen('generation'));
const mcpDialog = $('#mcp-dialog');
const mcpClient = $('#mcp-client');
const mcpText = $('#mcp-configuration');
const mcpMessage = $('#mcp-message');
const mcpInstall = $('#mcp-install');
const MCP_NAMES = { claude: 'Claude Code', 'claude-desktop': 'Claude Desktop', codex: 'Codex' };
let mcpConfig = null;
const mcpStates = { ok: ['Registrado', 'ok'], different: ['Registrado con otras rutas', 'warn'], missing: ['No registrado', 'off'], 'no-client': ['No encontrado en este equipo', 'off'] };
function showMcpStatus() {
  for (const [key, selector] of [['claude', '#mcp-claude-state'], ['claudeDesktop', '#mcp-claude-desktop-state'], ['codex', '#mcp-codex-state']]) {
    const element = $(selector), [label, className] = mcpStates[mcpConfig?.status?.[key]] || mcpStates.missing;
    element.textContent = label; element.className = className;
  }
}
function showMcpConfiguration() {
  if (!mcpConfig) return;
  const value = mcpClient.value;
  mcpText.value = value === 'claude' ? `${mcpConfig.claudeCommand}\n\n# Después, en Claude Code: /mcp para comprobar la conexión.` : value === 'claudeJson' ? JSON.stringify(mcpConfig.claudeJson, null, 2) : value === 'codex' ? mcpConfig.codex : JSON.stringify(mcpConfig.configuration, null, 2);
  $('#mcp-config-path').textContent = `Guardado también en ${value === 'codex' ? mcpConfig.saved.codex : value === 'claude' ? mcpConfig.saved.claude : mcpConfig.saved.json}`;
  const target = value === 'claude' ? 'claude' : value === 'claudeJson' ? 'claude-desktop' : value === 'codex' ? 'codex' : null;
  mcpInstall.hidden = !target;
  if (target) {
    const state = mcpConfig.status[target === 'claude-desktop' ? 'claudeDesktop' : target]; mcpInstall.dataset.target = target;
    mcpInstall.textContent = `${state === 'ok' ? 'Volver a registrar en ' : state === 'different' ? 'Actualizar en ' : 'Registrar en '}${MCP_NAMES[target]}`;
  }
}
async function openMcpConfiguration() {
  mcpMessage.textContent = '';
  try { mcpConfig = await window.voiceStudio.getMcpConfig(); showMcpStatus(); showMcpConfiguration(); mcpDialog.showModal(); }
  catch (error) { setStatus(`No se pudo preparar la configuración MCP: ${error.message}`); }
}
$('#settings-mcp-open').addEventListener('click', openMcpConfiguration);
mcpClient.addEventListener('change', () => { mcpMessage.textContent = ''; showMcpConfiguration(); });
mcpInstall.addEventListener('click', async () => {
  const target = mcpInstall.dataset.target, name = MCP_NAMES[target]; mcpInstall.disabled = true;
  try { const result = await window.voiceStudio.installMcp(target); mcpConfig.status = result.status; showMcpStatus(); showMcpConfiguration(); mcpMessage.textContent = `Registrado en ${result.file}. Se ha conservado una copia .bak-vsvoxi. Abre una sesión nueva de ${name}.`; }
  catch (error) { mcpMessage.textContent = `No se pudo registrar: ${error.message}`; }
  finally { mcpInstall.disabled = false; }
});
$('#mcp-copy').addEventListener('click', async () => { try { await navigator.clipboard.writeText(mcpText.value); } catch (_) { mcpText.select(); document.execCommand('copy'); } mcpMessage.textContent = 'Configuración copiada.'; });
$('#mcp-close').addEventListener('click', () => mcpDialog.close());
$('#active-audio-generation').addEventListener('click', () => showScreen('generation'));
$('#projects-refresh').addEventListener('click', refreshProjects);
$('#stt-refresh').addEventListener('click', refreshSttStatus);
$('#stt-engine').addEventListener('change', refreshSttStatus);
$('#stt-select-audio').addEventListener('click', async () => { const result = await window.voiceStudio.selectAudioFile({ title: 'Seleccionar audio para transcribir' }); if (!result.canceled) { sttAudioFile = result.filePath; $('#stt-audio-file').textContent = sttAudioFile; } });
$('#stt-select-runtime').addEventListener('click', async () => { const result = await window.voiceStudio.selectSttRuntime({ title: 'Seleccionar whisper-cli.exe' }); if (!result.canceled) $('#stt-runtime').value = result.filePath; });
$('#stt-select-model').addEventListener('click', async () => { if ($('#stt-engine').value !== 'whispercpp') return setStatus('Para faster-whisper escribe el nombre o ruta de una carpeta de modelo local.'); const result = await window.voiceStudio.selectSttModel({ title: 'Seleccionar modelo Whisper.cpp' }); if (!result.canceled) $('#stt-model').value = result.filePath; });
$('#stt-run').addEventListener('click', async () => { const input = sttAudioFile || currentAudioPath; const engine = $('#stt-engine').value; if (!input) return setStatus('Selecciona un audio o genera uno antes de transcribir.'); if (engine === 'fasterwhisper' && $('#stt-translate').checked) { $('#stt-status').textContent = 'La traducción todavía no está disponible con faster-whisper local.'; return; } const button = $('#stt-run'); button.disabled = true; $('#stt-status').textContent = 'Transcribiendo audio localmente…'; try { const result = await window.voiceStudio.transcribe({ input_path: input, engine, language: $('#stt-language').value, translate: $('#stt-translate').checked, executable: $('#stt-runtime').value.trim(), model: $('#stt-model').value.trim() }); window.sttSegments = result.segments || []; $('#stt-output').value = $('#stt-show-times').checked ? window.sttSegments.map(s => '[' + s.time + '] ' + s.text).join('\n') : result.text || ''; $('#stt-status').textContent = `Transcripción completada con ${result.engine === 'whispercpp' ? 'Whisper.cpp' : 'faster-whisper'}.`; setStatus('Transcripción STT completada.'); } catch (error) { $('#stt-status').textContent = `Error STT: ${error.message}`; setStatus(`No se pudo transcribir: ${error.message}`); } finally { button.disabled = false; } });
$('#engine').addEventListener('change', event => { if (event.target.value === 'Clonador de voz') focusClone(); });
$('#engine').addEventListener('change', renderEngineFields);
$('#load-voices').addEventListener('click', async () => { setStatus('Cargando voces de Edge TTS…'); try { const voices = await window.voiceStudio.listVoices(); const select = $('#engine-voice'); const locale = ($('#engine-locale')?.value || '').trim().toLowerCase(); const filtered = voices.filter(voice => !locale || voice.locale?.toLowerCase().startsWith(locale)); select.replaceChildren(...filtered.map(voice => { const option = document.createElement('option'); option.value = voice.short_name; option.textContent = `${voice.short_name} · ${voice.gender || ''}`; return option; })); setStatus(`Voces Edge cargadas: ${select.options.length}.`); } catch (error) { setStatus(error.message); } });

// ---------- Panel «Última locución»: estado, motor, voz, dónde se ejecuta y tiempo ----------
let reportTimer = null;
function formatSeconds(seconds) {
  if (seconds === null || seconds === undefined || Number.isNaN(Number(seconds))) return '—';
  const value = Number(seconds);
  const fmt = n => n.toLocaleString('es-ES', { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  if (value < 60) return `${fmt(value)} s`;
  return `${Math.floor(value / 60)} min ${fmt(value % 60)} s`;
}
function showGenerationReport({ state, engine, voice, backend, seconds, detail, note }) {
  const panel = $('#generation-report');
  panel.hidden = false;
  panel.dataset.state = state;
  document.body.classList.toggle('generating', state === 'running');
  clearInterval(reportTimer);
  const title = { running: 'Generando locución…', success: 'Locución generada', error: 'No se generó la locución' }[state];
  $('#generation-report-state').textContent = title;
  $('#generation-report-state').title = detail || '';
  $('#generation-report-engine').textContent = engine || '—';
  $('#generation-report-voice').textContent = voice || '—';
  $('#generation-report-backend').textContent = backend || 'Pendiente';
  const time = $('#generation-report-time');
  $('#generation-report-note').textContent = note || ''; $('#generation-report-note').hidden = !note;
  if (state === 'running') {
    const started = Date.now();
    time.textContent = '0 s';
    reportTimer = setInterval(() => { time.textContent = `${formatSeconds((Date.now() - started) / 1000)}…`; }, 1000);
  } else time.textContent = formatSeconds(seconds);
  if (state !== 'running') { try { localStorage.setItem('vsvoxi.lastReport', JSON.stringify({ state, engine, voice, backend, seconds, note })); } catch {} }
}
window.showGenerationReport = showGenerationReport;
try { const last = JSON.parse(localStorage.getItem('vsvoxi.lastReport') || 'null'); if (last) showGenerationReport(last); } catch {}
const selectedVoiceLabel = () => { const field = $('#engine-voice'); return field?.selectedOptions?.[0]?.textContent?.trim() || field?.value?.trim() || '—'; };
$('#prepare-generation').addEventListener('click', async () => { const button = $('#prepare-generation'); const engine = $('#engine').value; const definition = engineDefinitions[engine]; const voiceLabel = selectedVoiceLabel(); button.disabled = true; generationState.textContent = 'Generando…'; setStatus(`Generando audio con ${definition.label}…`); showGenerationReport({ state: 'running', engine: definition.label, voice: voiceLabel, backend: 'Pendiente' }); try { const result = await window.voiceStudio.generateVoice({ engine, text: $('#voice-text').value, voice: $('#engine-voice')?.value, language: $('#engine-language')?.value, model: $('#engine-model')?.value, instruct: $('#engine-instruct')?.value, speed: $('#engine-speed')?.value, key: $('#engine-key')?.value, region: $('#engine-region')?.value, accent: $('#engine-accent')?.value, temperature: $('#engine-temperature')?.value, length_scale: $('#engine-length')?.value, rate: signed($('#motor-rate').value, '%'), pitch: signed($('#motor-pitch').value, 'Hz'), volume: signed($('#motor-volume').value, '%'), name: `${engine}_render` }); cutSegments = []; selectionStart = null; selectionEnd = null; await loadAudioInEditor(result.path, result.url, `${Math.round(result.bytes / 1024)} KB generado`); registerGeneratedTake(result); showGenerationReport({ state: 'success', engine: result.engine_label || definition.label, voice: voiceLabel !== '—' ? voiceLabel : result.voice, backend: result.backend, seconds: result.elapsed_seconds, note: result.note }); setStatus(`Audio generado con ${definition.label}.`); } catch (error) { generationState.textContent = 'Error de generación'; showGenerationReport({ state: 'error', engine: definition.label, voice: voiceLabel, backend: 'No disponible', detail: error.message }); setStatus(error.message); } finally { button.disabled = false; } });
$('#clear-text').addEventListener('click', () => { $('#voice-text').value = ''; generationState.textContent = 'Texto limpiado'; setStatus('Texto limpiado.'); });
[['motor-rate', 'motor-rate-value', '%'], ['motor-pitch', 'motor-pitch-value', 'Hz'], ['motor-volume', 'motor-volume-value', '%'], ['edit-volume', 'edit-volume-value', '%'], ['fx-intensity', 'fx-intensity-value', '%'], ['fx-echo-delay', 'fx-echo-delay-value', 'ms'], ['fx-bits', 'fx-bits-value', ' bits'], ['fx-metal', 'fx-metal-value', 'dB']].forEach(([input, output, suffix]) => { $(`#${input}`)?.addEventListener('input', event => { if (input.startsWith('motor-')) $(`#${output}`).value = event.target.value; else setRangeOutput(output, event.target.value, suffix); rebuildLiveFx(); }); });
[['motor-rate','motor-rate-value'],['motor-pitch','motor-pitch-value'],['motor-volume','motor-volume-value']].forEach(([range, number]) => { $(`#${number}`).addEventListener('input', event => { const control = $(`#${range}`); const value = Math.max(Number(control.min), Math.min(Number(control.max), Number(event.target.value) || 0)); control.value = value; event.target.value = value; }); });
EQ_BANDS.forEach(band => $(`#${band.id}`)?.addEventListener('input', () => { updateEqOutputs(); rebuildLiveFx(); }));
[['clone-rate', 'clone-rate-value', '%'], ['clone-pitch', 'clone-pitch-value', 'Hz'], ['clone-volume', 'clone-volume-value', '%']].forEach(([input, output, suffix]) => { $(`#${input}`)?.addEventListener('input', event => setRangeOutput(output, event.target.value, suffix)); });

$('#clear-selection').addEventListener('click', () => { selectionStart = null; selectionEnd = null; redrawWaveforms(); });
$('#add-cut').addEventListener('click', () => { if (selectionStart === null || selectionEnd === null || Math.abs(selectionEnd - selectionStart) < .02) return setStatus('Selecciona un tramo de la onda antes de añadir un recorte.'); cutSegments.push([Math.min(selectionStart, selectionEnd), Math.max(selectionStart, selectionEnd)]); cutSegments.sort((a, b) => a[0] - b[0]); selectionStart = null; selectionEnd = null; redrawWaveforms(); setStatus('Recorte marcado en rojo: al reproducir se salta. Pulsa «Aplicar edición» para eliminarlo del audio.'); });
$('#undo-cut').addEventListener('click', () => { cutSegments.pop(); redrawWaveforms(); setStatus('Último recorte deshecho.'); });
$('#clear-cuts').addEventListener('click', () => { cutSegments = []; redrawWaveforms(); setStatus('Recortes limpiados.'); });
$('#clear-splits').addEventListener('click', () => { splitPoints = []; redrawWaveforms(); setStatus('Divisiones quitadas.'); });
['cursor', 'select', 'cut'].forEach(mode => $(`#${mode}-tool`).addEventListener('click', () => setEditorMode(mode)));
function splitAtCursor() { if (!waveformDuration) return setStatus('Genera o abre un audio antes de dividirlo.'); const point = selectionStart !== null && selectionEnd !== null ? Math.max(selectionStart, selectionEnd) : cursorSeconds; if (point <= .02 || point >= waveformDuration - .02) return setStatus('Coloca el cursor dentro de la onda para dividir.'); if (!splitPoints.some(value => Math.abs(value - point) < .02)) splitPoints.push(point); splitPoints.sort((a, b) => a - b); cursorSeconds = point; redrawWaveforms(); setStatus(`División marcada en ${formatTime(point)}. Reproducir se detiene al final de cada parte. Pulsa «Crear partes» para separarlas.`); }
$('#split-audio').addEventListener('click', splitAtCursor);
$('#make-parts').addEventListener('click', async () => {
  if (cutSegments.length) return setStatus('Tienes recortes sin aplicar. Pulsa «Aplicar edición y crear toma» y divide después.');
  const button = $('#make-parts'); button.disabled = true;
  try {
    setStatus('Generando partes del audio…');
    const result = await window.voiceStudio.splitAudio({ input_path: currentAudioPath, duration: waveformDuration, split_points: splitPoints, name: 'audio_dividido' });
    const takes = result.files.map((file, index) => addAudioTake(file, { name: `Parte ${index + 1} de ${result.files.length}` }));
    await openTake(takes[0], `${result.files.length} partes generadas`);
    setStatus(`Audio dividido en ${result.files.length} partes. Las tienes en «Tomas del proyecto»; pulsa Guardar para conservarlas.`);
  } catch (error) { setStatus(error.message); } finally { button.disabled = false; }
});
$('#play-toggle').addEventListener('click', togglePlay);
$('#play-stop').addEventListener('click', stopPlay);
['play', 'pause', 'ended'].forEach(name => audioPlayer.addEventListener(name, updateTransport));
audioPlayer.addEventListener('play', playbackLoop);
audioPlayer.addEventListener('ended', () => { playUntil = null; });
audioPlayer.addEventListener('play', () => { activateLiveFx().catch(error => setStatus(`Audio en tiempo real no disponible: ${error.message}`)); });
audioPlayer.addEventListener('timeupdate', followPlayback);
audioPlayer.addEventListener('seeked', () => { if (audioPlayer.paused) { cursorSeconds = audioPlayer.currentTime || 0; redrawWaveforms(); } });
wireLevels();
$('#apply-edit').addEventListener('click', async () => {
  if (!currentAudioPath) return setStatus('Genera o abre un audio antes de editarlo.');
  const button = $('#apply-edit'); button.disabled = true; setStatus('Aplicando la edición con FFmpeg…');
  try {
    const cuts = cutSegments.slice(); const { input_path, duration, cuts: own, silence, volume, effect, fx: config, ...levels } = editPayload();
    const result = await window.voiceStudio.renderAudio({ input_path, duration, cuts: own, silence, volume, effect, fx: config, ...levels, name: 'audio_edit' });
    await loadAudioInEditor(result.path, result.url, `${Math.round(result.bytes / 1024)} KB editado`);
    registerEditedTake(result, cuts, { effect, volume, config, ...levels });
    resetFxControls(); // El audio nuevo ya los lleva: si siguieran puestos se oirían dos veces.
    setStatus(cuts.length ? `Edición aplicada: ${cuts.length} recorte(s) eliminado(s) del audio. La toma anterior sigue en la lista.` : 'Edición aplicada y registrada como nueva toma.');
  } catch (error) { setStatus(error.message); } finally { button.disabled = false; }
});

function wireWaveCanvas(canvas, compact = false) {
  canvas.addEventListener('pointerdown', event => { if (!waveformDuration) return; canvas.setPointerCapture(event.pointerId); dragStart = ratioAt(canvas, event) * waveformDuration; if (compact || editorMode === 'cursor') { const range = selectionRange(); if (range && (dragStart < range[0] || dragStart > range[1])) { selectionStart = null; selectionEnd = null; } seekTo(dragStart); return; } selectionStart = dragStart; selectionEnd = dragStart; redrawWaveforms(); });
  canvas.addEventListener('pointermove', event => { if (compact || dragStart === null || editorMode === 'cursor') return; selectionEnd = ratioAt(canvas, event) * waveformDuration; redrawWaveforms(); });
  canvas.addEventListener('pointerup', event => { if (compact) { dragStart = null; return; } if (dragStart === null) return; if (editorMode !== 'cursor') { selectionEnd = ratioAt(canvas, event) * waveformDuration; if (editorMode === 'cut' && selectionStart !== null && selectionEnd !== null && Math.abs(selectionEnd - selectionStart) >= .02) { cutSegments.push([Math.min(selectionStart, selectionEnd), Math.max(selectionStart, selectionEnd)]); cutSegments.sort((a, b) => a[0] - b[0]); selectionStart = null; selectionEnd = null; setStatus('Recorte marcado en rojo: al reproducir se salta. Pulsa «Aplicar edición» para eliminarlo del audio.'); } } dragStart = null; redrawWaveforms(); });
}
wireWaveCanvas(waveformCanvas); wireWaveCanvas(previewCanvas, true);
document.addEventListener('keydown', event => {
  if (event.ctrlKey || event.metaKey) {
    if (event.key === '+' || event.key === '=') { event.preventDefault(); stepZoom(1); }
    else if (event.key === '-') { event.preventDefault(); stepZoom(-1); }
    else if (event.key === '0') { event.preventDefault(); setZoom(1); }
    return;
  }
  if (event.altKey || currentScreen !== 'editor' || document.querySelector('dialog[open]') || !$('#project-modal').hidden) return;
  const target = document.activeElement?.tagName;
  if (['INPUT', 'TEXTAREA', 'SELECT', 'AUDIO'].includes(target) && document.activeElement.type !== 'range' && document.activeElement.type !== 'checkbox') return;
  if (event.key.toLowerCase() === 's') { event.preventDefault(); splitAtCursor(); }
  // En un botón o una casilla, la barra espaciadora conserva su función normal.
  else if (event.key === ' ' && target !== 'BUTTON' && target !== 'SUMMARY' && document.activeElement.type !== 'checkbox') { event.preventDefault(); togglePlay(); }
});
$('#zoom-out').addEventListener('click', () => stepZoom(-1)); $('#zoom-in').addEventListener('click', () => stepZoom(1)); $('#zoom-reset').addEventListener('click', () => setZoom(1));
$('#open-audio').addEventListener('click', async () => { try { const result = await window.voiceStudio.selectAudioFile({ title: 'Abrir audio en el editor' }); if (result.canceled) return; await loadAudioInEditor(result.filePath, window.voiceStudio.toUrl(result.filePath), 'Audio abierto'); addAudioTake({ path: result.filePath }, { name: result.filePath.split(/[\\/]/).pop() }); setStatus('Audio abierto en el editor.'); } catch (error) { setStatus(`No se pudo abrir el audio: ${error.message}`); } });

$$('.editor-tab').forEach(tab => tab.addEventListener('click', () => { $$('.editor-tab').forEach(item => item.classList.toggle('active', item === tab)); $$('.editor-tab-panel').forEach(panel => panel.classList.toggle('active', panel.dataset.editorPanel === tab.dataset.editorTab)); }));
const FX_MODULES = { radio: 'fx-radio-enabled', echo: 'fx-echo-enabled', robot: 'fx-robot-enabled', bitcrusher: 'fx-crusher-enabled' };
function setFxControl(id, value) { const input = $(`#${id}`); input.value = value; input.dispatchEvent(new Event('input')); }
function applyPreset() {
  const select = $('#effect-preset'); const preset = select.value;
  // Cada preset sustituye al anterior; para combinar varios están las casillas.
  if (preset !== 'custom') Object.entries(FX_MODULES).forEach(([name, id]) => { $(`#${id}`).checked = preset === name; });
  if (preset === 'none') { $('#fx-eq-enabled').checked = false; setFxControl('fx-metal', 0); }
  $('#fx-summary').textContent = preset === 'none' ? 'Sin efectos.' : preset === 'custom' ? 'Cadena manual: combina módulos y ajusta cada control.' : `Preset seleccionado: ${select.options[select.selectedIndex].text}. Ajusta la fuerza con Intensidad.`;
  rebuildLiveFx();
}
function resetFxControls() { resetLevels(); $('#effect-preset').value = 'none'; applyPreset(); setFxControl('edit-volume', 0); setFxControl('fx-intensity', 100); }
$('#effect-preset').addEventListener('change', applyPreset);
Object.values(FX_MODULES).forEach(id => $(`#${id}`).addEventListener('change', () => { if ($('#effect-preset').value !== 'warm') $('#effect-preset').value = 'custom'; }));
$$('#fx-radio-enabled, #fx-echo-enabled, #fx-robot-enabled, #fx-crusher-enabled, #fx-eq-enabled').forEach(input => input.addEventListener('change', rebuildLiveFx));
$('#live-fx-enabled').addEventListener('change', rebuildLiveFx);

function renderFilesList(node, files) { node.textContent = files.length ? files.map((file, index) => `${index + 1}. ${file.split(/[\\/]/).pop()}`).join('\n') : 'No hay archivos seleccionados.'; }
$('#fusion-add').addEventListener('click', async () => { const result = await window.voiceStudio.selectAudioFiles({ title: 'Seleccionar audios para fusionar' }); if (!result.canceled) { fusionFiles = result.filePaths; renderFilesList($('#fusion-files'), fusionFiles); } });
$('#fusion-run').addEventListener('click', async () => { const files = fusionFiles.length ? fusionFiles : (currentAudioPath ? [currentAudioPath] : []); if (files.length < 2) return setStatus('Selecciona al menos dos audios para fusionar.'); try { const result = await window.voiceStudio.mergeAudio({ input_paths: files, mode: $('#fusion-mode').value, cross: $('#fusion-mode').value === 'concat' ? Number($('#fusion-cross').value) || 0 : 0, lufs: Number($('#fusion-lufs').value) || null, name: $('#fusion-name').value }); await loadAudioInEditor(result.path, result.url, 'Audio fusionado'); addAudioTake(result, { name: 'Fusión de audios' }); setStatus('Fusión creada como nueva toma.'); } catch (error) { setStatus(error.message); } });
$('#conversion-select').addEventListener('click', async () => { const result = await window.voiceStudio.selectAudioFile({ title: 'Seleccionar audio para convertir' }); if (!result.canceled) { conversionFile = result.filePath; $('#conversion-file').textContent = conversionFile; } });
$('#conversion-run').addEventListener('click', async () => { const input = conversionFile || currentAudioPath; if (!input) return setStatus('Selecciona o genera un audio para convertirlo.'); try { const result = await window.voiceStudio.convertAudio({ input_path: input, profile: $('#conversion-format').value, name: $('#conversion-name').value }); if (result.canceled) return setStatus('Conversión cancelada.'); await loadAudioInEditor(result.path, result.url, 'Audio convertido'); addAudioTake(result, { name: 'Conversión de audio' }); setStatus('Conversión creada como nueva toma.'); } catch (error) { setStatus(error.message); } });
$('#idtag-select').addEventListener('click', async () => { const result = await window.voiceStudio.selectAudioFile({ title: 'Seleccionar audio para IDTAG' }); if (!result.canceled) { idtagFile = result.filePath; await loadIdTags(); } });
$('[data-editor-tab="idtag"]').addEventListener('click', loadIdTags);
$('#idtag-cover-select').addEventListener('click', async () => { const result = await window.voiceStudio.selectImageFile({ title: 'Seleccionar carátula IDTAG' }); if (!result.canceled) { idtagCoverFile = result.filePath; $('#idtag-cover-file').textContent = idtagCoverFile; $('#idtag-cover-image').src = result.url; $('#idtag-cover-preview').classList.add('has-image'); } });
$('#idtag-run').addEventListener('click', async () => {
  const input = idtagFile || currentAudioPath; if (!input) return setStatus('Selecciona o genera un audio para editar sus IDTAG.');
  const tags = Object.fromEntries(Object.entries(TAG_FIELDS).map(([key, id]) => [key, $(`#tag-${id}`).value]));
  const button = $('#idtag-run'); button.disabled = true;
  try {
    const result = await window.voiceStudio.writeIdTags({ input_path: input, cover_path: idtagCoverFile, tags, in_place: true, clear_empty: idtagLoadedPath === input });
    // Si el proyecto ya guardó una copia de esta toma, al guardar de nuevo se actualiza con los datos nuevos.
    const take = input === currentAudioPath && currentProject?.takes.find(item => item.id === currentProject.active_take_id);
    if (take?.clean_audio && !take._source_path && (await takeAudioPath(take)) !== input) take._source_path = input;
    idtagLoadedPath = input;
    setStatus(`${idtagCoverFile ? 'Metadatos y carátula guardados' : 'Metadatos guardados'} en el mismo archivo: ${result.path}`);
  } catch (error) { setStatus(error.message); } finally { button.disabled = false; }
});

async function refreshCloneProfiles(selectName = '') {
  try {
    cloneProfiles = await window.voiceStudio.listCloneProfiles();
    const select = $('#clone-profile');
    select.replaceChildren(...cloneProfiles.map(profile => { const option = document.createElement('option'); option.value = profile.name; option.textContent = `${profile.name} · ${profile.language}`; return option; }));
    if (!cloneProfiles.length) { const option = document.createElement('option'); option.value = ''; option.textContent = 'Sin perfiles guardados'; select.append(option); return; }
    select.value = selectName || select.value || cloneProfiles[0].name;
    const profile = cloneProfiles.find(item => item.name === select.value) || cloneProfiles[0];
    select.value = profile.name; $('#clone-profile-name').value = profile.name; $('#clone-language').value = profile.language || 'es'; cloneSampleFile = profile.sample; $('#clone-sample-file').textContent = profile.sample || 'Sin muestra seleccionada.'; $('#clone-reference-text').value = profile.reference_text || '';
  } catch (error) { $('#clone-status').textContent = `No se pudieron cargar los perfiles: ${error.message}`; }
}
$('#clone-profile').addEventListener('change', () => { const profile = cloneProfiles.find(item => item.name === $('#clone-profile').value); if (!profile) return; $('#clone-profile-name').value = profile.name; $('#clone-language').value = profile.language || 'es'; cloneSampleFile = profile.sample; $('#clone-sample-file').textContent = profile.sample || 'Sin muestra seleccionada.'; $('#clone-reference-text').value = profile.reference_text || ''; });
$('#clone-select-sample').addEventListener('click', async () => { const result = await window.voiceStudio.selectAudioFile({ title: 'Seleccionar WAV de referencia para clonar' }); if (!result.canceled) { cloneSampleFile = result.filePath; $('#clone-sample-file').textContent = cloneSampleFile; } });
$('#clone-save-profile').addEventListener('click', async () => { if (!$('#clone-profile-name').value.trim() || !cloneSampleFile || !$('#clone-reference-text').value.trim()) return setStatus('Completa nombre, WAV y transcripción exacta para guardar el perfil.'); try { $('#clone-status').textContent = 'Guardando perfil local…'; const result = await window.voiceStudio.saveCloneProfile({ name: $('#clone-profile-name').value, sample_path: cloneSampleFile, language: $('#clone-language').value, reference_text: $('#clone-reference-text').value }); await refreshCloneProfiles(result.name); $('#clone-status').textContent = result.warning ? `Perfil guardado solo para OpenVoice. ${result.warning}` : 'Perfil guardado: muestra preparada para Qwen3 Base con OpenVINO (24 kHz).'; setStatus(`Perfil de clonación guardado: ${result.name}`); } catch (error) { $('#clone-status').textContent = error.message; setStatus(error.message); } });
$('#clone-refresh').addEventListener('click', () => refreshCloneProfiles());
$('#clone-generate').addEventListener('click', async () => { const profile = $('#clone-profile').value; if (!profile) return setStatus('Selecciona un perfil de voz clonada.'); const button = $('#clone-generate'); button.disabled = true; const cloneEngine = $('#clone-engine').value; const engineName = cloneEngine === 'openvoice' ? 'OpenVoice V2' : 'Qwen3 Base'; showGenerationReport({ state: 'running', engine: engineName, voice: profile, backend: cloneEngine === 'openvoice' ? 'Pendiente' : 'OpenVINO · CPU' }); $('#clone-status').textContent = 'Cargando modelo local y generando…'; setStatus('Generando con el clonador local; la primera vez puede tardar.'); try { const result = await window.voiceStudio.generateClone({ profile, engine: $('#clone-engine').value, text: $('#clone-text').value, rate: signed($('#clone-rate').value, '%'), pitch: signed($('#clone-pitch').value, 'Hz'), volume: signed($('#clone-volume').value, '%'), name: 'clone_render' }); await loadAudioInEditor(result.path, result.url, `${Math.round(result.bytes / 1024)} KB · voz clonada`); addAudioTake(result, { name: `Clon · ${profile}`, tts: { mode: 'Voz clonada', profile, engine: result.engine, text: $('#clone-text').value, rate: signed($('#clone-rate').value, '%'), pitch: signed($('#clone-pitch').value, 'Hz'), volume: signed($('#clone-volume').value, '%') } }); currentProject.creation = { system: 'Voz clonada', voice: profile }; $('#clone-status').textContent = `Audio generado con ${result.engine_label || engineName} · ${result.backend || ''}.`; showGenerationReport({ state: 'success', engine: result.engine_label || engineName, voice: result.profile || profile, backend: result.backend, seconds: result.elapsed_seconds, note: result.note }); setStatus('Voz clonada generada y cargada en el editor.'); } catch (error) { $('#clone-status').textContent = error.message; showGenerationReport({ state: 'error', engine: engineName, voice: profile, backend: 'No disponible', detail: error.message }); setStatus(error.message); } finally { button.disabled = false; } });

$('#preview-edit').addEventListener('click', () => focusEditor('effects')); $('#preview-cut').addEventListener('click', () => { setEditorMode('select'); focusEditor('effects'); setStatus('Modo selección activo: arrastra sobre la onda y pulsa Añadir recorte.'); }); $('#preview-fusion').addEventListener('click', () => focusEditor('fusion')); $('#preview-conversion').addEventListener('click', () => focusEditor('conversion')); $('#preview-idtag').addEventListener('click', () => focusEditor('idtag'));
function selectExportProfile() {
  return new Promise(resolve => {
    const modal = document.createElement('dialog'); modal.className = 'about-dialog';
    const title = document.createElement('h3'); title.textContent = 'Exportar audio';
    const label = document.createElement('label'); label.textContent = 'Formato de salida';
    const select = $('#conversion-format').cloneNode(true); select.removeAttribute('id'); label.append(select);
    const actions = document.createElement('div'); actions.className = 'transcript-toolbar';
    const cancel = document.createElement('button'); cancel.textContent = 'Cancelar'; cancel.className = 'secondary-button';
    const confirm = document.createElement('button'); confirm.textContent = 'Elegir destino y exportar'; confirm.className = 'primary-button';
    function finish(value) { modal.close(); modal.remove(); resolve(value); }
    cancel.onclick = () => finish(null); confirm.onclick = () => finish(select.value);
    modal.addEventListener('cancel', event => { event.preventDefault(); finish(null); });
    actions.append(cancel, confirm); modal.append(title,label,actions); document.body.append(modal); modal.showModal();
  });
}
$('#export-audio-top').addEventListener('click', async () => {
  if (!currentAudioPath) return setStatus('Genera o abre un audio antes de exportar.');
  const button = $('#export-audio-top'); button.disabled = true;
  try {
    const profile = await selectExportProfile();
    if (!profile) return setStatus('Exportación cancelada.');
    setStatus('Elige nombre, formato y destino para renderizar el audio.');
    const result = await window.voiceStudio.exportAudio({ ...editPayload(), profile });
    setStatus(result.canceled ? 'Exportación cancelada.' : 'Audio renderizado y guardado: ' + result.path);
  } catch(error) { setStatus('Error al exportar audio: ' + error.message); }
  finally { button.disabled = false; }
});
$$('.nav-item[data-screen]').forEach(item => item.addEventListener('click', () => { const screen = item.dataset.screen || 'generation'; if (screen === 'editor') focusEditor('effects'); else if (screen === 'clone') focusClone(); else showScreen(screen); }));
const resizer = $('#dashboard-resizer'); let resizing = false; resizer.addEventListener('pointerdown', event => { resizing = true; resizer.classList.add('dragging'); resizer.setPointerCapture(event.pointerId); }); resizer.addEventListener('pointermove', event => { if (!resizing) return; const grid = $('.dashboard-grid'); const rect = grid.getBoundingClientRect(); const left = Math.max(420, Math.min(rect.width - 380, event.clientX - rect.left)); grid.style.gridTemplateColumns = `${left}px 8px minmax(300px, 1fr)`; redrawWaveforms(); }); resizer.addEventListener('pointerup', () => { resizing = false; resizer.classList.remove('dragging'); });
window.addEventListener('resize', redrawWaveforms);
if (zoomLevel !== 1) setZoom(zoomLevel);
renderEngineFields(); setRangeOutput('edit-volume-value', 0, '%'); setRangeOutput('clone-rate-value', 0, '%'); setRangeOutput('clone-pitch-value', 0, 'Hz'); setRangeOutput('clone-volume-value', 0, '%'); updateEqOutputs(); updateProjectLabel(); showScreen('generation'); refreshRuntime().finally(() => setTimeout(() => window.__TAURI__?.core?.invoke('app_ready').catch(() => {}), 60)); refreshCloneProfiles();
