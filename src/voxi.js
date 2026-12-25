// Panel de Voxi. El modelo y las herramientas viven en el proceso principal (core/voxi-service.cjs);
// aquí solo se muestra la conversación y se pide permiso antes de cualquier acción que cree o cambie archivos.
(() => {
  if (!window.voxi) return;
  // Cada animación tiene 4 fotogramas: del gesto neutro a la expresión completa. No se repiten en bucle: el gesto se
  // hace una vez y Voxi se queda en la pose final. Solo «trabajando» y «hablando» se repiten, mientras dura la acción.
  // intro: fotogramas al entrar · hold: pose en la que se queda · outro: gesto al salir hacia otro estado
  // loop: repetición mientras dure · fidget: gesto suelto de vez en cuando (parpadeo, ala) · ms: velocidad
  const CHOREO = {
    idle:       { intro: [0], hold: 0, fidget: { frames: [2, 0], ms: 150, every: [6000, 11000] } },
    escuchando: { intro: [0, 1, 2], ms: 200, hold: 2, outro: [3] },
    pensando:   { intro: [0, 1, 2, 3], ms: 240, hold: 3, fidget: { frames: [2, 3], ms: 320, every: [3500, 5500] } },
    procesando: { intro: [0, 1], ms: 170, loop: [1, 2, 3, 2], loopMs: 200 },
    hablando:   { loop: [0, 1, 2, 3, 2, 1], loopMs: 140, outro: [0] },
    exito:      { intro: [0, 1, 2, 3], ms: 200, hold: 3 },
    aviso:      { intro: [0, 1, 2, 3], ms: 150, hold: 3 },
    error:      { intro: [0, 1, 2, 3], ms: 220, hold: 3 },
    durmiendo:  { intro: [0, 1, 2, 3], ms: 320, hold: 3, outro: [2, 1, 0] }
  };
  const LABELS = { idle: 'Listo para ayudarte', escuchando: 'Te escucho…', pensando: 'Pensando…', procesando: 'Trabajando…', hablando: 'Voxi', exito: '¡Hecho!', aviso: 'Necesito tu permiso', error: 'Algo ha fallado', durmiendo: 'Dormido' };
  for (const name of Object.keys(CHOREO)) { const image = new Image(); image.src = `./assets/voxi/${name}.webp`; }
  const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)').matches;

  const panel = document.createElement('section');
  panel.id = 'voxi-panel'; panel.setAttribute('role', 'dialog'); panel.setAttribute('aria-label', 'Asistente Voxi');
  panel.innerHTML = `<header><div class="voxi-avatar" role="img" aria-label="Voxi"><div class="voxi-sprite"></div></div><div><h2>Vo<span>x</span>i</h2><p id="voxi-state">Asistente de VS Voxi</p></div><div class="voxi-head-actions"><button type="button" class="voxi-icon" id="voxi-speak" title="Leer las respuestas en voz alta" aria-label="Leer las respuestas en voz alta">🔈</button><button type="button" class="voxi-icon" id="voxi-processes" title="Procesos" aria-label="Procesos">📋</button><button type="button" class="voxi-icon" id="voxi-memory" title="Lo que he aprendido de ti" aria-label="Lo que he aprendido de ti">🧠</button><button type="button" class="voxi-icon" id="voxi-new" title="Nueva conversación" aria-label="Nueva conversación">↺</button><button type="button" class="voxi-icon" id="voxi-close" title="Cerrar" aria-label="Cerrar">✕</button></div></header><div id="voxi-log" aria-live="polite"></div><div id="voxi-files" aria-label="Audios adjuntos" hidden></div><form id="voxi-form"><button type="button" class="voxi-icon" id="voxi-attach" title="Adjuntar audios o una carátula" aria-label="Adjuntar audios o una carátula">📎</button><textarea id="voxi-input" maxlength="1500" rows="1" placeholder="Escribe a Voxi…" aria-label="Mensaje para Voxi"></textarea><button type="submit" class="primary-button small">Enviar</button></form><div class="voxi-drop" aria-hidden="true">Suelta aquí tus audios</div>`;
  document.body.append(panel);

  // Botón de asistente (flotante, abajo a la derecha): abre y cierra el panel y avisa si Voxi espera permiso.
  const launcher = document.createElement('button');
  launcher.id = 'voxi-launcher'; launcher.type = 'button';
  launcher.setAttribute('aria-label', 'Abrir asistente Voxi'); launcher.setAttribute('aria-expanded', 'false'); launcher.setAttribute('aria-controls', 'voxi-panel');
  launcher.innerHTML = `<svg class="wave-icon" viewBox="0 0 64 64" aria-hidden="true"><defs><filter id="voxi-glow" x="-60%" y="-60%" width="220%" height="220%"><feGaussianBlur stdDeviation="2.2" result="blur"/><feMerge><feMergeNode in="blur"/><feMergeNode in="SourceGraphic"/></feMerge></filter></defs><circle cx="32" cy="32" r="28" fill="#241044" stroke="#b58aff" stroke-width="2"/><g stroke="#eee0ff" stroke-width="3" stroke-linecap="round" filter="url(#voxi-glow)"><path d="M16 28v8 M24 22v20 M32 15v34 M40 23v18 M48 28v8"/></g></svg><span class="voxi-badge" aria-hidden="true">!</span>`;
  document.body.append(launcher);

  const q = selector => panel.querySelector(selector);
  const log = q('#voxi-log'), input = q('#voxi-input'), form = q('#voxi-form'), stateLine = q('#voxi-state'), spriteBox = q('.voxi-sprite');
  const player = new Audio();
  let status = null, sprite = 'idle', settleTimer = null, greeted = false, working = false;

  // ---------- Avatar animado ----------
  let timers = [], entered = false;
  const clearTimers = () => { timers.forEach(clearTimeout); timers = []; };
  const later = (fn, ms) => timers.push(setTimeout(fn, ms));
  function frame(name, index) { spriteBox.style.backgroundImage = `url(./assets/voxi/${name}.webp)`; spriteBox.style.backgroundPosition = `${index * 100 / 3}% 0`; }
  function play(name, frames, ms, done) {
    let i = 0;
    const step = () => { frame(name, frames[i]); i += 1; if (i < frames.length) later(step, ms); else if (done) later(done, ms); };
    step();
  }
  function loop(name, frames, ms) { let i = 0; const step = () => { frame(name, frames[i % frames.length]); i += 1; later(step, ms); }; step(); }
  function fidget(name, c) {
    if (!c.fidget) return;
    const [min, max] = c.fidget.every;
    later(() => play(name, c.fidget.frames, c.fidget.ms, () => { frame(name, c.hold); fidget(name, c); }), min + Math.random() * (max - min));
  }
  function enter(name) {
    const c = CHOREO[name];
    if (reducedMotion) { frame(name, c.hold ?? c.loop?.[0] ?? 0); return; }
    const settle = () => { if (c.loop) loop(name, c.loop, c.loopMs); else { frame(name, c.hold); fidget(name, c); } };
    if (c.intro) play(name, c.intro, c.ms || 200, settle); else settle();
  }
  // Cambia de estado con transición: el gesto de salida del anterior (si tiene) y la entrada del nuevo.
  // Pedir el mismo estado otra vez no reinicia el gesto: así no se repite.
  function animate(name) {
    if (!CHOREO[name]) name = 'idle';
    const previous = sprite;
    if (previous === name && entered) return;
    entered = true;
    clearTimers();
    sprite = name;
    const out = CHOREO[previous]?.outro;
    if (previous !== name && out && !reducedMotion) play(previous, out, CHOREO[previous].ms || 160, () => enter(name));
    else enter(name);
  }
  function setSprite(name, label, { settle } = {}) {
    clearTimeout(settleTimer);
    animate(name);
    stateLine.textContent = label || LABELS[name];
    launcher.classList.toggle('busy', ['pensando', 'procesando'].includes(name));
    launcher.classList.toggle('needs', name === 'aviso');
    if (settle) settleTimer = setTimeout(() => setSprite(restingSprite()), settle);
  }
  const restingSprite = () => !status?.installed ? 'durmiendo' : 'idle';
  frame('idle', 0);

  // ---------- Mensajes ----------
  const scroll = () => { log.scrollTop = log.scrollHeight; };
  function bubble(kind, text) { const node = document.createElement('div'); node.className = 'msg ' + kind; node.textContent = text; log.append(node); scroll(); return node; }
  function note(text) { const node = document.createElement('div'); node.className = 'note'; node.textContent = text; log.append(node); scroll(); }
  function chips(items) {
    const box = document.createElement('div'); box.className = 'voxi-chips';
    for (const text of items) { const button = document.createElement('button'); button.type = 'button'; button.textContent = text; button.onclick = () => { input.value = text; form.requestSubmit(); }; box.append(button); }
    log.append(box); scroll();
  }
  const toolRows = new Map();
  function toolStart(data) { const row = document.createElement('div'); row.className = 'tool run'; row.textContent = data.title; log.append(row); toolRows.set(data.name, row); scroll(); setSprite('procesando', `Usando: ${data.title}`); }
  function toolEnd(data) {
    const row = toolRows.get(data.name) || (() => { const r = document.createElement('div'); log.append(r); return r; })();
    toolRows.delete(data.name);
    row.className = 'tool ' + (data.ok ? 'ok' : 'fail');
    row.textContent = data.ok ? data.title : `${data.title}: ${data.error}`;
    // Al dividir o generar varias locuciones quedan varios audios.
    for (const audio of data.audios?.length ? data.audios : data.audio ? [data.audio] : []) audioCard(audio, data.title);
    if (data.ok && (data.profiles || ['voice_adapt_profile_to_qwen', 'voice_profile_from_audio'].includes(data.name))) refreshCloneProfiles();
    // Las voces que genera Voxi también aparecen en el panel «Última locución».
    if (data.ok && data.generation && window.showGenerationReport) window.showGenerationReport({ state: 'success', engine: data.generation.engine, voice: data.generation.voice, backend: data.generation.backend, seconds: data.generation.elapsed_seconds, note: data.generation.note });
    setSprite(data.ok ? 'exito' : 'error', data.ok ? '¡Hecho!' : 'Esa herramienta ha fallado', { settle: data.ok ? 1600 : 0 });
    scroll();
  }
  let lastAudio = null;
  async function intoProject(audio, title) {
    await loadAudioInEditor(audio.path, audio.url, 'Audio de Voxi');
    addAudioTake({ path: audio.path }, { name: `Voxi · ${title}`.slice(0, 60), tts: { mode: 'Voxi', text: title } });
  }
  function audioCard(audio, title) {
    lastAudio = { audio, title };
    const box = document.createElement('div'); box.className = 'voxi-audio';
    const name = document.createElement('span'); name.textContent = audio.path.split(/[\\/]/).pop(); name.title = audio.path;
    const element = document.createElement('audio'); element.controls = true; window.voiceStudio.playable(audio.url).then(url => { element.src = url; }).catch(() => {});
    const row = document.createElement('div'); row.className = 'row';
    const open = document.createElement('button'); open.type = 'button'; open.className = 'secondary-button small'; open.textContent = 'Abrir en el editor';
    open.onclick = async () => {
      try {
        await intoProject(audio, title);
        focusEditor('effects');
        setStatus('Audio de Voxi cargado como nueva toma.');
      } catch (error) { setStatus(error.message); }
    };
    const reveal = document.createElement('button'); reveal.type = 'button'; reveal.className = 'secondary-button small'; reveal.textContent = 'Mostrar archivo';
    reveal.onclick = () => window.voiceStudio.revealOutput(audio.path).catch(error => setStatus(error.message));
    row.append(open, reveal);
    box.append(name, element, row); log.append(box); scroll();
  }
  // Guardar, abrir o empezar un proyecto: lo hace el programa, que pregunta antes de sobrescribir o de perder tomas.
  async function projectTask({ action, name, path }) {
    const row = document.createElement('div'); row.className = 'tool run'; row.textContent = { save: 'Guardar proyecto', open: 'Abrir proyecto', new: 'Proyecto nuevo' }[action]; log.append(row); scroll();
    const end = (ok, text) => { row.className = 'tool ' + (ok ? 'ok' : 'fail'); row.textContent = text; setSprite(ok ? 'exito' : 'error', ok ? '¡Hecho!' : 'No se ha hecho', { settle: 1600 }); scroll(); };
    try {
      if (action === 'save') {
        // Lo último que ha hecho Voxi entra en el proyecto si no hay nada abierto.
        if (!currentProject?.takes?.length && lastAudio) await intoProject(lastAudio.audio, lastAudio.title);
        if (!currentProject?.takes?.length) return end(false, 'No hay ningún audio en el proyecto. Genera uno o ábrelo en el editor y vuelve a pedírmelo.');
        const result = await saveCurrentProject({ name, quiet: true });
        return end(result.ok, result.text);
      }
      if (currentProject?.takes?.some(take => take._source_path)) {
        const answer = await openProjectModal({ title: 'Hay tomas sin guardar', message: 'Si sigues, se pierden las tomas del proyecto actual que no has guardado.', showCancel: true, confirmText: 'Seguir' });
        if (!answer?.confirmed) return end(false, 'No he cambiado de proyecto.');
      }
      if (action === 'open') { const ok = await openSavedProject(path); return end(ok, ok ? `Proyecto «${name}» abierto.` : `No se pudo abrir el proyecto «${name}».`); }
      await startNewProject();
      if (name) { document.querySelector('#project-name-input').value = name; projectNameTyped = true; }
      end(true, name ? `Proyecto nuevo «${name}». Se guardará con ese nombre cuando me lo pidas.` : 'Proyecto nuevo.');
    } catch (error) { end(false, error.message); }
  }
  // Lo que Voxi ha entendido al preguntar: solo se apunta si la persona dice que sí. No bloquea la conversación.
  function lessonCard(lesson) {
    const card = document.createElement('div'); card.className = 'voxi-card voxi-lesson';
    const text = document.createElement('p'); text.textContent = `¿Lo apunto? «${lesson.from}» significa «${lesson.to}».`;
    const detail = document.createElement('small'); detail.textContent = 'Lo entenderé así la próxima vez. Puedes borrarlo en «Lo que he aprendido».';
    const row = document.createElement('div'); row.className = 'row';
    const no = document.createElement('button'); no.type = 'button'; no.className = 'secondary-button small'; no.textContent = 'No';
    const yes = document.createElement('button'); yes.type = 'button'; yes.className = 'primary-button small'; yes.textContent = 'Apuntar';
    const close = (ok, message) => card.replaceWith(Object.assign(document.createElement('div'), { className: 'tool ' + (ok ? 'ok' : 'fail'), textContent: message }));
    no.onclick = () => close(false, 'No lo he apuntado.');
    yes.onclick = async () => {
      yes.disabled = no.disabled = true;
      try { await window.voxi.learnWord(lesson); close(true, `Apuntado: «${lesson.from}» significa «${lesson.to}».`); } catch (error) { close(false, error.message); }
    };
    row.append(no, yes); card.append(text, detail, row); log.append(card); scroll();
  }
  // «Te lo enseño»: la persona lo hace en el programa y aquí se van viendo los pasos apuntados.
  let watchCard = null;
  function showWatch() {
    watchCard?.remove();
    const card = document.createElement('div'); card.className = 'voxi-card voxi-watch';
    const text = document.createElement('p'); text.textContent = 'Estoy tomando nota.';
    const detail = document.createElement('small'); detail.textContent = 'Hazlo en el programa como siempre. Apunto los pasos, no los textos ni los archivos.';
    const steps = document.createElement('ol'), row = document.createElement('div'); row.className = 'row';
    const no = document.createElement('button'); no.type = 'button'; no.className = 'secondary-button small'; no.textContent = 'Cancelar';
    const yes = document.createElement('button'); yes.type = 'button'; yes.className = 'primary-button small'; yes.textContent = 'Ya está';
    const close = () => { card.remove(); watchCard = null; };
    no.onclick = async () => { close(); await window.voxi.watch(null); note('He dejado de tomar nota.'); };
    yes.onclick = () => { close(); run(() => window.voxi.watchEnd()); };
    row.append(no, yes); card.append(text, detail, steps, row); log.append(card); watchCard = card; scroll();
  }
  function offerWatch(said) {
    document.querySelectorAll('.voxi-teach').forEach(old => old.remove());
    const box = document.createElement('div'); box.className = 'voxi-chips voxi-teach';
    const button = document.createElement('button'); button.type = 'button'; button.textContent = 'Te lo enseño';
    button.onclick = async () => { box.remove(); try { await window.voxi.watch(said); showWatch(); } catch (error) { note(error.message); } };
    box.append(button); log.append(box); scroll();
  }
  function pendingCard(pending) {
    const card = document.createElement('div'); card.className = 'voxi-card' + (pending.destructive ? ' destructive' : '');
    const text = document.createElement('p'); text.textContent = pending.summary;
    const detail = document.createElement('small'); detail.textContent = pending.external ? `Herramienta del servidor MCP «${pending.external}».` : pending.name === 'voice_write_tags' ? 'Se escribe en el mismo archivo. El sonido no cambia.' : 'Se creará un archivo nuevo; no se toca nada de lo que ya tienes.';
    // El nombre del perfil se puede cambiar antes de crearlo.
    let rename = null;
    if (pending.rename) {
      if (!pending.process) text.textContent = pending.summary.replace(/ «.*?»/, '');
      detail.textContent = 'Usa solo voces de personas que te hayan dado permiso. El audio original no cambia.';
      rename = document.createElement('label'); rename.className = 'voxi-rename'; rename.append('Nombre del perfil');
      const field = document.createElement('input'); field.type = 'text'; field.maxLength = 40; field.value = pending.rename;
      field.onkeydown = event => { if (event.key === 'Enter') { event.preventDefault(); yes.click(); } };
      rename.append(field);
    }
    const row = document.createElement('div'); row.className = 'row';
    const remember = document.createElement('label');
    if (!pending.destructive && !pending.process && pending.name !== 'voice_profile_from_audio') { remember.innerHTML = '<input type="checkbox"> No preguntar más en esta conversación'; }
    const no = document.createElement('button'); no.type = 'button'; no.className = 'secondary-button small'; no.textContent = 'No';
    const yes = document.createElement('button'); yes.type = 'button'; yes.className = 'primary-button small'; yes.textContent = 'Hacer';
    // `other`: ha pedido otra cosa sin contestar, y el programa ya retira lo propuesto.
    const answer = (approve, other = false) => {
      if (asked !== answer) return;
      asked = null;
      const name = rename?.querySelector('input').value.trim();
      if (pending.process && name) pending.summary += ` · Perfil: «${name}»`;
      else if (name && name !== pending.rename) pending.summary = pending.summary.replace(`«${pending.rename}»`, `«${name}»`);
      yes.disabled = no.disabled = true;
      // La tarjeta se queda como registro de una línea de lo que se autorizó.
      card.replaceWith(Object.assign(document.createElement('div'), { className: 'tool ' + (approve ? 'ok' : 'fail'), textContent: (approve ? 'Autorizado: ' : other ? 'Sin hacer: ' : 'Rechazado: ') + pending.summary }));
      if (other) return;
      run(() => window.voxi.confirm({ id: pending.id, approve, name, remember: !!remember.querySelector('input')?.checked }), approve ? 'procesando' : 'pensando');
    };
    yes.onclick = () => answer(true); no.onclick = () => answer(false);
    row.append(remember, no, yes); card.append(text, ...(rename ? [rename] : []), detail, row); log.append(card); scroll();
    setSprite('aviso');
    asked = answer;
    input.focus(); // No el botón: quien esté escribiendo aceptaría sin querer con la barra espaciadora.
  }
  function installCard() {
    const box = document.createElement('div'); box.className = 'voxi-install';
    box.innerHTML = '<strong>Mi cerebro todavía no está instalado</strong><span>Es un componente opcional de unos 1,9 GB que funciona sin conexión. Mientras tanto puedes usar todas las herramientas desde los menús.</span>';
    const button = document.createElement('button'); button.type = 'button'; button.className = 'primary-button small'; button.textContent = 'Ir a Componentes';
    button.onclick = () => { showScreen('settings'); document.querySelector('#components-panel')?.scrollIntoView({ behavior: 'smooth' }); };
    box.append(button); log.append(box); scroll();
  }

  // ---------- Conversación ----------
  async function speak(text) {
    if (!status?.settings?.speak || !text) return;
    try {
      const result = await window.voxi.speak(text);
      if (!result) return;
      player.src = await window.voiceStudio.playable(result.url); clearTimeout(settleTimer); setSprite('hablando', 'Hablando…');
      await player.play();
    } catch (_) { /* La voz es opcional: si Edge no responde, queda el texto. */ }
  }
  player.addEventListener('ended', () => setSprite(restingSprite()));

  // El cuadro de texto no se bloquea nunca: mientras trabaja se puede ir escribiendo, y el botón pasa a ser «Parar».
  const submit = form.querySelector('[type="submit"]');
  let turn = 0, asked = null, clockTimer = null;
  function setWorking(value) {
    working = value; submit.textContent = value ? 'Parar' : 'Enviar'; submit.classList.toggle('stop', value);
    clearInterval(clockTimer);
    input.placeholder = value ? 'Estoy con lo anterior…' : asked ? 'Responde sí o no, o pide otra cosa' : 'Escribe a Voxi…';
    // Con el modelo en un equipo lento puede tardar un minuto o más: que se vea que sigue en marcha.
    const since = Date.now();
    if (value) clockTimer = setInterval(() => { input.placeholder = `Estoy con lo anterior… ${Math.round((Date.now() - since) / 1000)} s`; }, 1000);
  }
  async function run(task, sprite = 'pensando') {
    const mine = ++turn;
    setWorking(true); setSprite(sprite);
    try {
      const result = await task();
      if (mine !== turn) return; // Se ha empezado otra conversación.
      if (result.cancelled) for (const [name, row] of toolRows) { row.className = 'tool fail'; row.textContent += ' · parado'; toolRows.delete(name); }
      for (const warning of result.warnings || []) note('Servidor MCP no disponible: ' + warning);
      if (result.pending) { pendingCard(result.pending); return; }
      if (result.reply) { bubble('bot', result.reply); setSprite('hablando', 'Voxi', { settle: Math.min(4200, 900 + result.reply.length * 28) }); speak(result.reply); }
      if (result.project) { setWorking(false); await projectTask(result.project); }
      if (result.lesson) lessonCard(result.lesson);
      if (result.watching) showWatch(); else if (watchCard && (result.lesson || result.process)) { watchCard.remove(); watchCard = null; }
      if (result.doubt) offerWatch(result.doubt);
      if (result.process) openProcesses(result.process);
    } catch (error) {
      if (mine !== turn) return;
      bubble('bot error', error.message);
      setSprite('error', 'Algo ha fallado', { settle: 5000 });
      if (/no está instalada/.test(error.message)) installCard();
    } finally {
      if (mine === turn) {
        setWorking(false);
        if (!asked && !document.querySelector('dialog[open]')) input.focus();
        await refreshStatus();
      }
    }
  }

  // ---------- Audios adjuntos ----------
  // Se quedan puestos hasta que se quitan, para poder pedir varias cosas con el mismo audio.
  let files = [];
  const fileBox = q('#voxi-files'), MAX_FILES = 10;
  const clock = seconds => `${Math.floor(Math.round(seconds) / 60)}:${String(Math.round(seconds) % 60).padStart(2, '0')}`;
  function renderFiles() {
    fileBox.hidden = !files.length;
    fileBox.replaceChildren(...files.map(file => {
      const item = document.createElement('span'), name = document.createElement('span'), time = document.createElement('small'), remove = document.createElement('button');
      item.className = 'voxi-file'; name.textContent = file.name; name.title = file.path; time.textContent = file.image ? 'imagen' : clock(file.seconds);
      remove.type = 'button'; remove.textContent = '✕'; remove.title = 'Quitar'; remove.setAttribute('aria-label', `Quitar ${file.name}`);
      remove.onclick = () => { files = files.filter(other => other !== file); renderFiles(); input.focus(); };
      item.append(name, time, remove); return item;
    }));
  }
  async function attach(paths) {
    const added = paths.filter(path => !files.some(file => file.path === path));
    if (!added.length) return;
    try {
      const result = await window.voxi.attach(added);
      const first = !files.length;
      files = [...files, ...result.files];
      if (files.length > MAX_FILES) { files = files.slice(0, MAX_FILES); result.rejected.push(`Puedo trabajar con ${MAX_FILES} archivos a la vez como mucho.`); }
      renderFiles();
      for (const reason of new Set(result.rejected)) note(reason);
      const sounds = files.filter(file => !file.image);
      if (result.files.some(file => file.image) && !working) chips(['Ponle esta carátula']);
      if (first && sounds.length && !working) chips(sounds.length > 1 ? ['Crea perfiles de voz con estos audios', 'Transcríbelos', 'Únelos uno tras otro'] : ['Crea un perfil de voz con este audio', 'Transcribe este audio', 'Convierte este audio a MP3']);
    } catch (error) { note(error.message); }
    input.focus();
  }
  q('#voxi-attach').onclick = async () => { const result = await window.voiceStudio.selectAudioFiles({ title: 'Adjuntar audios o una carátula para Voxi', images: true }); if (!result.canceled) attach(result.filePaths); };
  window.voxi.onDrop((type, paths) => {
    const ready = panel.classList.contains('open') && !document.querySelector('dialog[open]');
    panel.classList.toggle('dropping', ready && type === 'enter');
    if (ready && type === 'drop') attach(paths);
  });

  function stop() { setSprite(sprite, 'Parando…'); window.voxi.cancel().catch(() => {}); }
  form.addEventListener('submit', event => {
    event.preventDefault();
    const text = input.value.trim();
    if (working) { if (event.submitter === submit) stop(); else if (text) setSprite(sprite, 'Lo tengo escrito. Espera o pulsa «Parar».'); return; }
    if (!text) return;
    input.value = ''; const said = bubble('user', text);
    if (asked) {
      const plain = text.toLowerCase().normalize('NFD').replace(/[^a-z ]/g, '').trim();
      if (/^(si|vale|ok|si hazlo|hazlo|hacer|adelante|de acuerdo|confirmo|si por favor)$/.test(plain)) return asked(true);
      if (/^(no|no gracias|no lo hagas|cancela|cancelar|dejalo|mejor no)$/.test(plain)) return asked(false);
      asked(false, true);
    }
    if (files.length) said.append(Object.assign(document.createElement('small'), { textContent: '📎 ' + files.map(file => file.name).join(', ') }));
    const context = { files: files.map(file => file.path), audioPath: typeof currentAudioPath === 'string' ? currentAudioPath : null, screen: typeof currentScreen === 'string' ? currentScreen : null, project: document.querySelector('#project-name-input')?.value || null };
    run(() => window.voxi.send({ text, context }));
  });
  input.addEventListener('keydown', event => { if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) { event.preventDefault(); form.requestSubmit(); } });
  input.addEventListener('input', () => { if (!working && status?.installed) setSprite(input.value ? 'escuchando' : 'idle'); });

  window.voxi.onEvent(data => {
    if (data.type === 'tool-start') toolStart(data);
    else if (data.type === 'tool-progress') { const row = toolRows.get(data.name); if (row) row.textContent = data.title; }
    else if (data.type === 'tool-end') toolEnd(data);
    else if (data.type === 'watched') { watchCard?.querySelector('ol').append(...data.steps.map(step => Object.assign(document.createElement('li'), { textContent: step }))); scroll(); }
    else if (data.type === 'state') {
      if (data.state === 'thinking') setSprite('pensando');
      else if (data.state === 'starting') setSprite('procesando', 'Despertando… (la primera vez tarda un poco)');
      else if (data.state === 'waiting') setSprite('aviso');
    }
  });

  async function refreshStatus() {
    try { status = await window.voxi.status(); } catch (_) { status = null; }
    q('#voxi-speak').classList.toggle('on', !!status?.settings?.speak);
    q('#voxi-speak').textContent = status?.settings?.speak ? '🔊' : '🔈';
    return status;
  }
  window.refreshVoxiStatus = async () => { await refreshStatus(); if (!working) setSprite(restingSprite()); };

  async function open() {
    panel.classList.add('open');
    launcher.setAttribute('aria-expanded', 'true'); launcher.setAttribute('aria-label', 'Cerrar asistente Voxi');
    await refreshStatus();
    if (!greeted) {
      greeted = true;
      if (!status?.installed) {
        setSprite('durmiendo');
        bubble('bot', '¡Hola! Soy Voxi. Puedo generar voces, convertir y editar audio o transcribir por ti, pero primero necesito mi componente de IA.');
        installCard();
      } else {
        setSprite('idle');
        bubble('bot', '¡Hola! Soy Voxi. Dime qué quieres hacer con tu voz o tu audio. Puedes adjuntarme audios con 📎 o arrastrarlos hasta aquí.');
        chips(['¿Qué motores y perfiles tengo?', 'Genera una prueba con Elvira: «Hola, soy Voxi»', 'Convierte el audio activo a WAV 16 kHz', 'Transcribe el audio activo']);
      }
    } else setSprite(working ? sprite : restingSprite());
    if (!working) input.focus();
  }
  function close() { panel.classList.remove('open'); player.pause(); launcher.setAttribute('aria-expanded', 'false'); launcher.setAttribute('aria-label', 'Abrir asistente Voxi'); launcher.focus(); }
  window.openVoxi = open;
  // Misma API que el botón de demostración (Voxi-boton-animado.html).
  window.VoxiAssistant = Object.freeze({ setState: name => setSprite(name), open, close });
  launcher.addEventListener('click', () => panel.classList.contains('open') ? close() : open());
  q('#voxi-close').onclick = close;
  q('#voxi-new').onclick = async () => { turn++; asked = null; toolRows.clear(); await window.voxi.reset(); files = []; renderFiles(); log.replaceChildren(); greeted = false; setWorking(false); open(); };
  q('#voxi-speak').onclick = async () => { await window.voxi.saveSettings({ speak: !status?.settings?.speak }); await refreshStatus(); note(status.settings.speak ? 'Leeré mis respuestas en voz alta.' : 'Dejo de leer en voz alta.'); };
  document.addEventListener('keydown', event => { if (event.key === 'Escape' && panel.classList.contains('open') && !document.querySelector('dialog[open]')) close(); });
  window.voxiScreenChanged = () => {};

  // Arrastrar el panel por la cabecera.
  const header = q('header'); let drag = null;
  header.addEventListener('pointerdown', event => { if (event.target.closest('button')) return; const rect = panel.getBoundingClientRect(); drag = { x: event.clientX - rect.left, y: event.clientY - rect.top }; header.setPointerCapture(event.pointerId); });
  header.addEventListener('pointermove', event => {
    if (!drag) return;
    const left = Math.max(8, Math.min(innerWidth - panel.offsetWidth - 8, event.clientX - drag.x));
    const top = Math.max(8, Math.min(innerHeight - 80, event.clientY - drag.y));
    Object.assign(panel.style, { left: left + 'px', top: top + 'px', right: 'auto', bottom: 'auto' });
  });
  header.addEventListener('pointerup', () => { drag = null; });

  // ---------- Procesos ----------
  const processDialog = document.createElement('dialog'); processDialog.className = 'voxi-servers-dialog voxi-process-dialog';
  processDialog.innerHTML = '<div class="panel-heading"><div><span class="step-badge gold">VOXI</span><h3>Procesos</h3></div></div><div data-view="list"><p>Un proceso son varios pasos seguidos con un nombre. Cada paso usa el audio del anterior. Para lanzarlo, dime su nombre en el chat o pulsa «Ejecutar».</p><div class="voxi-memory-list"></div></div><form data-view="edit" novalidate><label>Nombre<input name="name" maxlength="40" placeholder="Por ejemplo: cuña de radio" autocomplete="off"></label><ol class="voxi-steps"></ol><button type="button" class="secondary-button small" data-add>+ Añadir paso</button><label class="voxi-memory-toggle"><input type="checkbox" name="ask"> Pedirme permiso antes de ejecutarlo</label></form><p class="voxi-servers-message" role="status"></p><div class="row"><button type="button" class="secondary-button" data-back>Volver</button><button type="button" class="secondary-button" data-close>Cerrar</button><button type="button" class="primary-button" data-new>Nuevo proceso</button><button type="button" class="primary-button" data-save>Guardar</button></div>';
  document.body.append(processDialog);
  const p$ = selector => processDialog.querySelector(selector);
  const processForm = p$('form'), stepList = p$('.voxi-steps'), processMessage = p$('.voxi-servers-message');
  let processData = null, editing = null;
  const el = (tag, props = {}) => Object.assign(document.createElement(tag), props);
  const choice = (pairs, value, label) => { const select = el('select'); select.setAttribute('aria-label', label); if (value && !pairs.some(([id]) => id === value)) pairs = [[value, `${value.split('|').pop()} (no disponible)`], ...pairs]; for (const [id, text] of pairs) select.append(el('option', { value: id, textContent: text })); if (value !== null && value !== undefined && value !== '') select.value = value; return select; };
  function showProcesses(data) {
    processData = data; editing = null; processMessage.textContent = '';
    p$('[data-view="list"]').hidden = false; processForm.hidden = true; p$('[data-back]').hidden = p$('[data-save]').hidden = true; p$('[data-new]').hidden = p$('[data-close]').hidden = false;
    const rows = data.list.map(process => {
      const row = el('div', { className: 'voxi-memory-item' }), words = el('div');
      words.append(el('span', { textContent: process.name }), el('small', { textContent: process.labels.join(' → ') }));
      const actions = el('div', { className: 'voxi-process-actions' });
      const start = el('button', { type: 'button', className: 'primary-button small', textContent: 'Ejecutar' }), edit = el('button', { type: 'button', className: 'secondary-button small', textContent: 'Editar' }), remove = el('button', { type: 'button', className: 'secondary-button small', textContent: 'Borrar' });
      start.onclick = async () => {
        if (working) { processMessage.textContent = 'Voxi está ocupado. Termina antes lo que tiene pendiente.'; return; }
        // Si trabaja con un audio y no hay ninguno adjunto, se elige ahora; no se queda puesto, para elegir otro la próxima vez.
        let picked = false;
        if (process.needs_audio && !files.length && (process.asks_audio || typeof currentAudioPath !== 'string' || !currentAudioPath)) {
          const chosen = await window.voiceStudio.selectAudioFile({ title: `Audio para «${process.name}»` });
          if (chosen.canceled) return;
          await attach([chosen.filePath]);
          if (!files.length) { processMessage.textContent = 'No he podido abrir ese audio. Prueba con otro.'; return; }
          picked = true;
        }
        processDialog.close(); open();
        // Si le falta el texto o el perfil, se deja escrito el principio para completarlo.
        input.value = process.needs_text ? `${process.name}: ` : process.needs_profile ? `${process.name} con ` : process.name; input.focus();
        if (!process.needs_text && !process.needs_profile) { form.requestSubmit(); if (picked) { files = []; renderFiles(); } }
      };
      edit.onclick = () => editProcess(process);
      remove.onclick = async () => { if (remove.textContent === 'Borrar') { remove.textContent = '¿Seguro?'; return; } try { showProcesses(await window.voxi.processDelete(process.id)); } catch (error) { processMessage.textContent = error.message; } };
      actions.append(start, edit, remove); row.append(words, actions); return row;
    });
    if (!rows.length) rows.push(el('p', { textContent: 'Todavía no hay ninguno. Pulsa «Nuevo proceso» o escríbeme en el chat: «Cuando te diga cuña de radio: genera con Álvaro, ponle efecto radio y pásalo a MP3».' }));
    p$('.voxi-memory-list').replaceChildren(...rows);
  }
  function editProcess(process) {
    editing = { id: process.id || '', steps: (process.steps || []).map(step => ({ ...step })) };
    p$('[data-view="list"]').hidden = true; processForm.hidden = false; p$('[data-back]').hidden = p$('[data-save]').hidden = false; p$('[data-new]').hidden = p$('[data-close]').hidden = true;
    processForm.elements.name.value = process.name || ''; processForm.elements.ask.checked = process.ask !== false; processMessage.textContent = '';
    if (!editing.steps.length) editing.steps.push({ kind: 'generate' });
    renderSteps(); processForm.elements.name.focus();
  }
  function renderSteps() {
    const { kinds, voices, effects, merges, silences, bands, formats, profiles, languages, max } = processData.options;
    p$('[data-add]').disabled = editing.steps.length >= max;
    stepList.replaceChildren(...editing.steps.map((step, index) => {
      const row = el('li'), body = el('div', { className: 'voxi-step' });
      const kind = choice(kinds, step.kind, `Paso ${index + 1}: qué hacer`);
      kind.onchange = () => { editing.steps[index] = { kind: kind.value }; renderSteps(); };
      body.append(el('b', { textContent: `${index + 1}.` }), kind);
      const list = (pairs, label) => { const select = choice(pairs, step.value, label); step.value = select.value; select.onchange = () => { step.value = select.value; }; body.append(select); };
      const field = (key, props, label, unit) => { const input = el('input', { value: step[key] ?? '', ...props }); input.setAttribute('aria-label', label); input.oninput = () => { step[key] = input.value; }; body.append(input); if (unit) body.append(el('span', { textContent: unit })); };
      if (step.kind === 'generate') { list(voices, 'Voz'); if (step.rate === undefined) step.rate = 0; field('rate', { type: 'number', min: -50, max: 50 }, 'Velocidad', '% velocidad'); field('text', { type: 'text', className: 'wide', placeholder: 'Texto fijo (vacío: lo dices al pedirlo)' }, 'Texto fijo'); }
      else if (step.kind === 'audio') {
        const chosen = step.value ? [[step.value, step.value.split(/[\\/]/).pop()]] : [];
        const select = choice([['', 'El que adjunte al pedirlo'], ...chosen, ['?', chosen.length ? 'Elegir otro archivo…' : 'Siempre el mismo archivo…']], step.value, 'Audio');
        select.title = step.value || '';
        select.onchange = async () => {
          if (select.value !== '?') { step.value = select.value; renderSteps(); return; }
          const result = await window.voiceStudio.selectAudioFile({ title: 'Audio del proceso' }).catch(error => { processMessage.textContent = error.message; return { canceled: true }; });
          if (!result.canceled) step.value = result.filePath;
          renderSteps();
        };
        body.append(select);
      }
      else if (step.kind === 'profile') { if (!step.language) step.language = 'es'; const spoken = choice(languages, step.language, 'Idioma de la voz'); spoken.onchange = () => { step.language = spoken.value; }; body.append(spoken); field('value', { type: 'text', className: 'wide', maxLength: 40, placeholder: 'Nombre del perfil (vacío: lo eliges al pedirlo)' }, 'Nombre del perfil'); }
      else if (step.kind === 'effect') {
        const effect = choice(effects, step.value, 'Efecto'); step.value = effect.value;
        effect.onchange = () => { editing.steps[index] = { kind: 'effect', value: effect.value, intensity: step.intensity }; renderSteps(); };
        body.append(effect); field('intensity', { type: 'number', min: 0, max: 150, placeholder: '100' }, 'Intensidad', '% intensidad');
        if (step.value === 'echo') field('echo_delay', { type: 'number', min: 20, max: 1600, placeholder: '650' }, 'Retardo del eco', 'ms');
        if (step.value === 'bitcrusher') field('bits', { type: 'number', min: 3, max: 16, placeholder: '4' }, 'Bits', 'bits');
      }
      else if (step.kind === 'eq') {
        step.bands ||= {};
        const grid = el('div', { className: 'voxi-step-bands' });
        const band = (title, get, set) => { const label = el('label'), input = el('input', { type: 'number', min: -12, max: 12, step: .5, placeholder: '0', value: get() ?? '' }); input.oninput = () => set(input.value); label.append(el('span', { textContent: title }), input); grid.append(label); };
        for (const hz of bands) band(hz < 1000 ? `${hz} Hz` : `${hz / 1000} kHz`, () => step.bands[`eq_${hz}`], value => { step.bands[`eq_${hz}`] = value; });
        band('Metálico', () => step.metal, value => { step.metal = value; });
        body.append(grid, el('span', { textContent: 'dB, de −12 a 12' }));
      }
      else if (step.kind === 'fade') { field('in', { type: 'number', min: 0, max: 60, step: .5, placeholder: '0' }, 'Fundido de entrada', 's de entrada'); field('out', { type: 'number', min: 0, max: 60, step: .5, placeholder: '0' }, 'Fundido de salida', 's de salida'); }
      else if (step.kind === 'silence') { list(silences, 'Qué silencios'); field('min', { type: 'number', min: .1, max: 60, step: .1, placeholder: '0,5' }, 'Pausas de más de', 's o más'); field('keep', { type: 'number', min: 0, max: 10, step: .05, placeholder: '0,25' }, 'Lo que se deja', 's se dejan'); }
      else if (step.kind === 'normalize') {
        if (step.like) body.append(el('span', { textContent: `Como «${step.like.split(/[\\/]/).pop()}»` }));
        else field('value', { type: 'number', min: -40, max: -5, placeholder: '-16' }, 'Volumen', 'LUFS (−16 voz, −14 redes, −23 radio)');
        const even = el('input', { type: 'checkbox', checked: step.level === true }), line = el('label'); even.onchange = () => { step.level = even.checked; }; line.append(even, ' Nivelar las partes'); body.append(line);
      }
      else if (step.kind === 'keep') field('value', { type: 'text', placeholder: '10-20' }, 'Tramo que se queda, en segundos', 's (inicio-fin; -10: los 10 últimos)');
      else if (step.kind === 'split') field('value', { type: 'text', className: 'wide', placeholder: '4 partes · cada 10 · 10; 25' }, 'Cómo dividir');
      else if (step.kind === 'merge') {
        list(merges, 'Cómo unir'); step.files ||= [];
        const files = el('ol', { className: 'voxi-step-files' });
        step.files.forEach((file, at) => { const item = el('li', { title: file }), drop = el('button', { type: 'button', className: 'icon-button', textContent: '✕', title: 'Quitar audio' }); drop.setAttribute('aria-label', `Quitar audio ${at + 1}`); drop.onclick = () => { step.files.splice(at, 1); renderSteps(); }; item.append(el('span', { textContent: file ? file.split(/[\\/]/).pop() : 'El audio de ese momento' }), drop); files.append(item); });
        const add = (text, run) => { const button = el('button', { type: 'button', className: 'button ghost', textContent: text }); button.onclick = run; body.append(button); };
        if (step.files.length) body.append(files); else body.append(el('span', { textContent: 'Los que adjunte al pedirlo' }));
        add('+ Archivo', async () => { const result = await window.voiceStudio.selectAudioFile({ title: 'Audio que unir' }).catch(error => { processMessage.textContent = error.message; return { canceled: true }; }); if (!result.canceled) { step.files.push(result.filePath); renderSteps(); } });
        if (step.value === 'append') field('cross', { type: 'number', min: 0, max: 30, step: .5, placeholder: '0' }, 'Fundido entre audios', 's de fundido entre ellos');
        field('lufs', { type: 'number', min: -40, max: -5, placeholder: 'igual' }, 'Volumen igualado', 'LUFS cada uno');
        add('+ El audio de ese momento', () => { step.files.push(''); renderSteps(); });
      }
      else if (step.kind === 'tags') { step.tags ||= {}; for (const [key, title] of [['title', 'Título'], ['artist', 'Artista'], ['album', 'Álbum'], ['album_artist', 'Artista del álbum'], ['track', 'Número de pista'], ['genre', 'Género'], ['date', 'Año'], ['comment', 'Comentario']]) { const input = el('input', { type: 'text', maxLength: 200, placeholder: title, value: step.tags[key] || '' }); input.setAttribute('aria-label', title); input.oninput = () => { step.tags[key] = input.value; }; body.append(input); } }
      else if (step.kind === 'transcribe') list([['', 'En su idioma'], ['en', 'Traducir al inglés']], 'Idioma del texto');
      else if (step.kind === 'convert') list(formats, 'Formato');
      else if (step.kind === 'adapt') list([['', 'El perfil que diga al pedirlo'], ...profiles.map(name => [name, name])], 'Perfil');
      else if (step.kind === 'volume') field('value', { type: 'number', min: -90, max: 100, placeholder: '20' }, 'Cambio de volumen', '% (negativo para bajar)');
      else if (step.kind === 'cut') field('value', { type: 'text', placeholder: '1-2,5' }, 'Tramo en segundos', 's (inicio-fin)');
      else if (step.kind !== 'transcribe') field('value', { type: 'number', min: 0, step: .1, placeholder: '1' }, 'Segundos', 'segundos');
      const tools = el('div', { className: 'voxi-step-tools' });
      const tool = (text, title, disabled, run) => { const button = el('button', { type: 'button', className: 'icon-button', textContent: text, title, disabled }); button.setAttribute('aria-label', `${title} (paso ${index + 1})`); button.onclick = () => { run(); renderSteps(); }; tools.append(button); };
      const move = to => { const [item] = editing.steps.splice(index, 1); editing.steps.splice(to, 0, item); };
      tool('↑', 'Subir', index === 0, () => move(index - 1)); tool('↓', 'Bajar', index === editing.steps.length - 1, () => move(index + 1)); tool('✕', 'Quitar', false, () => editing.steps.splice(index, 1));
      row.append(body, tools); return row;
    }));
  }
  async function openProcesses(draft) { try { showProcesses(await window.voxi.processes()); if (draft) editProcess(draft); if (!processDialog.open) processDialog.showModal(); } catch (error) { note(error.message); } }
  q('#voxi-processes').onclick = () => openProcesses();
  p$('[data-new]').onclick = () => editProcess({});
  p$('[data-add]').onclick = () => { editing.steps.push({ kind: editing.steps.length ? 'effect' : 'generate' }); renderSteps(); };
  p$('[data-back]').onclick = () => showProcesses(processData);
  p$('[data-close]').onclick = () => processDialog.close();
  async function saveProcess() { try { const name = processForm.elements.name.value; showProcesses(await window.voxi.processSave({ id: editing.id, name, ask: processForm.elements.ask.checked, steps: editing.steps })); processMessage.textContent = `Guardado. Para lanzarlo, escríbeme «${name.trim()}».`; } catch (error) { processMessage.textContent = error.message; } }
  p$('[data-save]').onclick = saveProcess;
  processForm.onsubmit = event => { event.preventDefault(); saveProcess(); };

  // ---------- Lo que ha aprendido ----------
  const memoryDialog = document.createElement('dialog'); memoryDialog.className = 'voxi-servers-dialog voxi-memory-dialog';
  memoryDialog.innerHTML = '<div class="panel-heading"><div><span class="step-badge gold">VOXI</span><h3>Lo que he aprendido</h3></div></div><p>Me fijo en cómo pides las cosas y en lo que apruebas. Se guarda solo en este equipo, sin el texto de tus locuciones ni las rutas de tus archivos. Para enseñarme algo, dímelo en el chat: «Recuerda que…» o «Cuando te diga la de siempre, es la voz de Álvaro».</p><label class="voxi-memory-toggle"><input type="checkbox"> Aprender de mis peticiones</label><div class="voxi-memory-list"></div><div class="row"><button type="button" class="secondary-button" data-clear>Borrar todo</button><button type="button" class="primary-button" data-close>Cerrar</button></div>';
  document.body.append(memoryDialog);
  const memoryList = memoryDialog.querySelector('.voxi-memory-list'), memoryToggle = memoryDialog.querySelector('input'), clearMemory = memoryDialog.querySelector('[data-clear]');
  const ENGINE_LABELS = { edge: 'Edge TTS', azure: 'Azure Speech', qwen: 'Qwen TTS', melo: 'MeloTTS', matxa: 'Matxa', clone: 'voz clonada', whispercpp: 'Whisper.cpp', fasterwhisper: 'faster-whisper' };
  const TOOL_LABELS = { voice_generate_audition: 'prueba de voz', voice_generate_narration: 'narración', voice_generate_batch: 'narraciones por escenas', voice_transcribe: 'transcribir', voice_adapt_profile_to_qwen: 'convertir perfil a Qwen3', voice_profile_from_audio: 'crear perfil de voz', voice_convert_audio: 'convertir', voice_merge_audio: 'fusionar', voice_split_audio: 'dividir', voice_write_tags: 'escribir etiquetas', voice_render_audio: 'editar' };
  function memoryRow(text, detail, id) {
    const row = document.createElement('div'); row.className = 'voxi-memory-item';
    const words = document.createElement('div'), title = document.createElement('span'), small = document.createElement('small');
    title.textContent = text; small.textContent = detail; words.append(title, small); row.append(words);
    const remove = document.createElement('button'); remove.type = 'button'; remove.className = 'icon-button danger'; remove.textContent = '✕'; remove.title = 'Olvidar'; remove.setAttribute('aria-label', `Olvidar: ${text}`);
    remove.onclick = async () => showMemory(await window.voxi.memoryDelete(id));
    row.append(remove); return row;
  }
  function showMemory(data) {
    memoryToggle.checked = data.enabled; clearMemory.disabled = !data.notes.length && !data.examples.length; clearMemory.textContent = 'Borrar todo';
    const heading = text => Object.assign(document.createElement('h4'), { textContent: text });
    const rows = [];
    if (data.notes.length) rows.push(heading('Me has pedido que recuerde'), ...data.notes.map(n => memoryRow(n.text, 'Lo tengo en cuenta siempre', n.id)).reverse());
    if (data.words?.length) rows.push(heading('Mi vocabulario'), ...data.words.map(w => memoryRow(`«${w.from}» → ${w.to}`, 'También en VOCABULARIO.md; se borra una a una', w.id)));
    if (data.examples.length) rows.push(heading('Cómo pides las cosas'), ...data.examples.map(e => memoryRow(e.phrase, [TOOL_LABELS[e.tool] || e.tool, ENGINE_LABELS[e.args.engine], e.args.profile || e.args.voice, e.args.effect !== 'none' && e.args.effect, e.times > 1 && `${e.times} veces`].filter(Boolean).join(' · '), e.id)).reverse());
    if (!rows.length) rows.push(Object.assign(document.createElement('p'), { textContent: 'Todavía no he aprendido nada.' }));
    memoryList.replaceChildren(...rows);
  }
  q('#voxi-memory').onclick = async () => { try { showMemory(await window.voxi.memory()); memoryDialog.showModal(); } catch (error) { note(error.message); } };
  memoryToggle.onchange = async () => showMemory(await window.voxi.memoryEnabled(memoryToggle.checked));
  // Segundo clic para confirmar, sin abrir otra ventana encima.
  clearMemory.onclick = async () => { if (clearMemory.textContent === 'Borrar todo') { clearMemory.textContent = '¿Seguro? Pulsa otra vez'; return; } showMemory(await window.voxi.memoryClear()); };
  memoryDialog.querySelector('[data-close]').onclick = () => memoryDialog.close();

  // ---------- Servidores MCP externos ----------
  const dialog = document.createElement('dialog'); dialog.className = 'voxi-servers-dialog';
  dialog.innerHTML = `<div class="panel-heading"><div><span class="step-badge gold">MCP</span><h3>Servidores MCP de Voxi</h3></div></div><p>Voxi ya tiene todas las herramientas de VS Voxi. Aquí puedes darle otras, por ejemplo las de Cinema Studio. Usa el mismo formato que Claude (<code>mcpServers</code> con <code>command</code>, <code>args</code> y <code>env</code>). Voxi pedirá permiso antes de usar cualquier herramienta de estos servidores que no sea solo de lectura.</p><textarea spellcheck="false"></textarea><p class="voxi-servers-message" role="status"></p><div class="row"><button type="button" class="secondary-button" data-import title="Añade los servidores que ya tienes registrados en Claude Code (~/.claude.json)">Copiar los de Claude Code</button><button type="button" class="secondary-button" data-close>Cerrar</button><button type="button" class="primary-button" data-save>Guardar</button></div>`;
  document.body.append(dialog);
  const area = dialog.querySelector('textarea'), message = dialog.querySelector('.voxi-servers-message');
  dialog.querySelector('[data-close]').onclick = () => dialog.close();
  dialog.querySelector('[data-import]').onclick = async () => {
    try { const result = await window.voxi.importClaudeServers(area.value); area.value = result.text; message.textContent = result.added.length ? `Añadidos: ${result.added.join(', ')}. Revisa y pulsa Guardar.` : 'No hay servidores nuevos en Claude Code.'; }
    catch (error) { message.textContent = error.message; }
  };
  dialog.querySelector('[data-save]').onclick = async () => {
    try { const result = await window.voxi.saveServers(area.value); message.textContent = result.servers.length ? `Guardado. Voxi conectará con: ${result.servers.join(', ')}.` : 'Guardado. Voxi usará solo las herramientas de VS Voxi.'; }
    catch (error) { message.textContent = error.message; }
  };
  document.querySelector('#settings-voxi-servers')?.addEventListener('click', async () => {
    message.textContent = '';
    area.value = await window.voxi.servers();
    dialog.showModal();
  });

  refreshStatus().then(() => setSprite(restingSprite()));
})();
