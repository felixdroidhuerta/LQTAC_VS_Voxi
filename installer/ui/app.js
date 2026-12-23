/* Pantallas del instalador y del desinstalador de VS Voxi. Voxi habla en el bocadillo de la izquierda.
   Las órdenes están en installer/src-tauri/src/setup.rs. */
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = id => document.getElementById(id);
const view = $('view');
const escape = s => String(s).replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`);
const gb = bytes => `${(bytes / 1e9).toFixed(1).replace('.', ',')} GB`;
const size = bytes => (bytes < 1e9 ? `${Math.max(1, Math.round(bytes / 1e6))} MB` : gb(bytes));
/** Mensajes de error sin las direcciones internas que añade la biblioteca de descargas. */
const clean = text => String(text ?? '').replace(/ for url \([^)]*\)/, '');
const errorText = e => clean(e instanceof Error ? e.message : e);
const CANCELLED = 'cancelado';

/** Componentes opcionales: los mismos que el catálogo de VS Voxi (src-tauri/src/components.rs). */
const MODULES = [
  { id: 'qwen', title: 'Clonación de voz y voces Qwen3', text: 'Voces Qwen3 y clonación con OpenVINO en el procesador, sin tarjeta gráfica. Lo necesita el Clonador de voz.', bytes: 3e9 },
  { id: 'melo', title: 'MeloTTS y OpenVoice V2', text: 'Más voces locales y clonación con OpenVoice.', bytes: 4.5e9 },
  { id: 'stt', title: 'Transcripción (STT)', text: 'Whisper.cpp y faster-whisper para pasar audio a texto sin conexión.', bytes: 1e9 },
  { id: 'voxi', title: 'Mi cerebro: la IA de Voxi', text: 'Un modelo pequeño para que charles conmigo por escrito, sin conexión.', bytes: 1.9e9 },
];
const NAME = Object.fromEntries(MODULES.map(m => [m.id, m.title]));

let status;
/** Componentes publicados en GitHub: null mientras se consulta o si no hay conexión. */
let published = null;

/** Mira qué componentes hay publicados (las mismas publicaciones que usa VS Voxi). */
async function checkPublished() {
  try {
    const response = await fetch('https://api.github.com/repos/felixdroidhuerta/LQTAC_VS_Voxi/releases?per_page=50', { headers: { Accept: 'application/vnd.github+json' } });
    if (!response.ok) return null;
    const releases = await response.json();
    const release = releases.find(r => !r.draft && !r.prerelease && r.tag_name?.startsWith('components-v') && r.assets?.some(a => a.name === 'components.json'));
    if (!release) return new Set();
    const manifest = release.assets.find(a => a.name === 'components.json');
    const data = await (await fetch(manifest.browser_download_url)).json().catch(() => null);
    return new Set((data?.components || []).map(c => c.id));
  } catch {
    return null;
  }
}
const choice = { dir: '', desktop: true, startMenu: true, modules: new Set(), clients: new Set(), open: true, deleteData: false };
let free = null;
let busy = false;

function say(text, pose) {
  const bubble = $('say');
  bubble.textContent = text;
  bubble.classList.remove('pop');
  void bubble.offsetWidth;
  bubble.classList.add('pop');
  if (pose === 'procesando' || pose === 'hablando') Voxi.play(pose);
  else Voxi.speak(text, pose || 'idle');
}

function steps(now, total) {
  $('steps').innerHTML = Array.from({ length: total }, (_, i) => `<li class="${i < now ? 'done' : i === now ? 'now' : ''}" aria-current="${i === now ? 'step' : 'false'}"></li>`).join('');
}

function screen(title, lead, content, actions) {
  view.innerHTML = `<h1>${title}</h1>${lead ? `<p class="lead">${lead}</p>` : ''}<div class="content">${content}</div><div class="actions">${actions}</div>`;
  view.focus();
}

const on = (id, fn, event = 'click') => document.getElementById(id)?.addEventListener(event, fn);
const close = () => invoke('close');
const modulesBytes = ids => [...ids].reduce((sum, id) => sum + (MODULES.find(m => m.id === id)?.bytes || 0), 0);
const updating = () => status.installed !== null;

// --- Instalar ------------------------------------------------------------------------------------

const STEPS = 6;

function welcome() {
  steps(0, STEPS);
  const update = updating();
  say(update ? '¡Hola de nuevo! Voy a poner al día VS Voxi. Tus proyectos, voces y audios no se tocan.' : '¡Hola! Soy Voxi. Te ayudo a instalar tu estudio de voz en un momento.');
  const previous = status.legacy ? ` Sustituye a la instalación anterior (${escape(status.installed || '1.x')}).` : '';
  screen(
    update ? 'Actualizar VS Voxi' : 'Bienvenida',
    update ? `Tienes instalada la versión ${escape(status.installed || 'anterior')}. Se instalará la ${escape(status.version)}.${previous}` : `VS Voxi ${escape(status.version)}: genera, clona y transcribe voces, edita audio y deja que te ayude con las herramientas.`,
    `${status.running ? openNotice(update ? 'actualizarlo' : 'instalarlo') : ''}
     <ul class="list">
       <li>Programa, FFmpeg y manual <span>${size(status.appSize)}</span></li>
       <li>Clonación, transcripción y mi IA <span>opcionales</span></li>
       <li>Conexión con Claude y Codex <span>opcional</span></li>
       <li class="keep">Tus proyectos, voces y audios <span>nunca se tocan</span></li>
     </ul>
     <p class="note">Se instala solo para tu usuario y no hace falta ser administrador.</p>`,
    `<button class="btn link" id="cancel">Cancelar</button><span class="spacer"></span>${status.running ? '<button class="btn" id="shut">Cerrar VS Voxi</button>' : ''}<button class="btn primary" id="next" ${status.running ? 'disabled' : ''}>${update ? 'Actualizar' : 'Empezar'}</button>`,
  );
  if (status.running) say('VS Voxi está abierto. Si quieres, lo cierro yo.', 'aviso');
  on('cancel', close);
  on('shut', () => shutDown(welcome));
  on('next', folder);
}

const openNotice = action => `<div class="alert">La ventana de VS Voxi está abierta y hay que cerrarla para poder ${action}. Guarda antes lo que tengas a medias.</div>`;

/** Cierra VS Voxi y vuelve a pintar la pantalla. El que usan Claude y Codex sin ventana se cierra solo al instalar. */
async function shutDown(redraw) {
  $('shut').disabled = true;
  try { status.running = await invoke('close_running', { dir: status.dir }); } catch (e) { status.running = true; }
  redraw();
  if (status.running) say('No he podido cerrarlo. Cierra tú la ventana de VS Voxi y prueba otra vez.', 'error');
  else say('Cerrado. Ya podemos seguir.', 'exito');
}

async function folder() {
  steps(1, STEPS);
  const update = updating();
  say(update ? 'Lo dejo donde estaba. Si quieres, cambia los accesos directos.' : '¿Dónde lo guardo? Te propongo tu carpeta de programas: no necesita permisos.', 'escuchando');
  const [space, open] = await Promise.all([invoke('space', { dir: choice.dir }), invoke('writable', { dir: choice.dir })]);
  free = space;
  const need = status.appSize;
  const short = free !== null && free < need;
  if (!open) say('Esa carpeta es del sistema y me pide permisos de administrador. Elige otra, por ejemplo la que te propuse.', 'aviso');
  screen(
    'Carpeta y accesos',
    '',
    `<div><label class="title" for="dir">Carpeta del programa</label>
       <div class="row"><input class="field" id="dir" value="${escape(choice.dir)}" ${update ? 'readonly' : ''} spellcheck="false" />${update ? '' : '<button class="btn" id="pick">Cambiar…</button>'}</div>
       <p class="note" style="margin-top:6px">Necesita <b>${size(need)}</b>${free !== null ? ` · Hay <b>${gb(free)}</b> libres` : ''}. Los componentes opcionales también se guardan aquí.</p></div>
     ${short ? '<div class="alert">No hay espacio suficiente en esa unidad.</div>' : ''}
     ${open ? '' : '<div class="alert">No se puede escribir en esa carpeta sin permisos de administrador. VS Voxi se instala solo para tu usuario y guarda aquí los componentes al descargarlos, así que necesita una carpeta tuya.</div>'}
     <label class="toggle"><input type="checkbox" class="check" id="desktop" ${choice.desktop ? 'checked' : ''} />Acceso directo en el escritorio</label>
     <label class="toggle"><input type="checkbox" class="check" id="start" ${choice.startMenu ? 'checked' : ''} />Acceso en el menú Inicio</label>`,
    `<button class="btn" id="back">Atrás</button><span class="spacer"></span><button class="btn primary" id="next" ${short || !open ? 'disabled' : ''}>Siguiente</button>`,
  );
  on('pick', async () => {
    const picked = await invoke('pick_folder', { current: choice.dir });
    if (picked) { choice.dir = picked; folder(); }
  });
  on('dir', e => { choice.dir = e.target.value; }, 'input');
  on('dir', () => folder(), 'change');
  on('desktop', e => { choice.desktop = e.target.checked; }, 'change');
  on('start', e => { choice.startMenu = e.target.checked; }, 'change');
  on('back', welcome);
  on('next', () => modules());
}

function modules(first = true) {
  steps(2, STEPS);
  const none = published instanceof Set && !MODULES.some(m => published.has(m.id) && !status.modules[m.id]);
  if (first) say(none ? 'Mis componentes pesados todavía no están publicados. Instala VS Voxi y los añadimos cuando estén, desde Configuración › Componentes.' : 'Puedo clonar voces, transcribir y charlar contigo, pero esas partes pesan. Elige solo lo que te apetezca: podrás añadirlas después.', none ? 'aviso' : 'pensando');
  const card = m => {
    const have = status.modules[m.id];
    const missing = !have && published instanceof Set && !published.has(m.id);
    if (missing) choice.modules.delete(m.id);
    const checked = have || choice.modules.has(m.id);
    return `<label class="option ${checked ? 'on' : ''} ${have || missing ? 'off' : ''}">
      <input type="checkbox" class="check" data-module="${m.id}" ${checked ? 'checked' : ''} ${have || missing ? 'disabled' : ''} />
      <span><strong>${m.title}</strong><p>${m.text}</p></span>
      ${have ? '<span class="chip ok">Ya instalado</span>' : missing ? '<span class="chip off">Aún no publicado</span>' : `<span class="size">~${gb(m.bytes)}</span>`}
    </label>`;
  };
  const extra = modulesBytes(choice.modules);
  const short = free !== null && extra + status.appSize > free;
  screen(
    'Componentes opcionales',
    'Se descargan de GitHub y funcionan sin conexión una vez instalados.',
    `${MODULES.map(card).join('')}
     ${extra ? `<p class="note">Descarga aproximada: <b>${gb(extra)}</b>. Se comprueba cada parte antes de activarla.</p>` : ''}
     ${published === null ? '<p class="note">No he podido consultar GitHub: si falla la descarga, podrás instalarlos después desde VS Voxi.</p>' : ''}
     ${short ? '<div class="alert">No hay espacio para descargar lo elegido.</div>' : ''}`,
    `<button class="btn" id="back">Atrás</button><span class="spacer"></span><button class="btn primary" id="next" ${short ? 'disabled' : ''}>Siguiente</button>`,
  );
  view.querySelectorAll('input[data-module]').forEach(input =>
    input.addEventListener('change', () => {
      if (input.checked) choice.modules.add(input.dataset.module);
      else choice.modules.delete(input.dataset.module);
      modules(false);
    }),
  );
  on('back', () => folder());
  on('next', () => connections());
}

function connections(first = true) {
  steps(3, STEPS);
  const found = status.clients.filter(c => c.detected);
  if (first) say(found.length ? `He visto ${found.map(c => c.name).join(' y ')} en tu equipo. Si me conectas, podrán usar mis herramientas de voz.` : 'Si usas Claude o Codex, puedo conectarme con ellos para que usen mis herramientas de voz.', 'escuchando');
  const card = c => `<label class="option ${choice.clients.has(c.id) ? 'on' : ''}">
      <input type="checkbox" class="check" data-client="${c.id}" ${choice.clients.has(c.id) ? 'checked' : ''} />
      <span><strong>${c.name}</strong><p>${c.id === 'claude' ? 'Servidor MCP en la configuración de usuario (~/.claude.json).' : c.id === 'claude-desktop' ? 'Servidor MCP en claude_desktop_config.json. Reinicia Claude Desktop para verlo.' : 'Servidor MCP en ~/.codex/config.toml.'}</p></span>
      ${c.detected ? '<span class="chip ok">Detectado</span>' : '<span class="chip off">No encontrado</span>'}
    </label>`;
  screen(
    'Conexión con Claude y Codex',
    'VS Voxi se registra como servidor MCP: genera voz, convierte, analiza y mezcla audio desde el chat.',
    `${status.clients.map(card).join('')}
     <p class="note">Se guarda una copia de cada configuración (.bak-vsvoxi) antes de cambiarla. Al desinstalar se quita la conexión.</p>`,
    `<button class="btn" id="back">Atrás</button><span class="spacer"></span><button class="btn primary" id="next">${updating() ? 'Actualizar' : 'Instalar'}</button>`,
  );
  view.querySelectorAll('input[data-client]').forEach(input =>
    input.addEventListener('change', () => {
      if (input.checked) choice.clients.add(input.dataset.client);
      else choice.clients.delete(input.dataset.client);
      connections(false);
    }),
  );
  on('back', () => modules(false));
  on('next', () => install());
}

function renderTasks(tasks, cancellable) {
  screen(
    updating() ? 'Actualizando' : 'Instalando',
    '',
    tasks.map(t => `<div class="task ${t.state === 'done' ? 'done' : ''} ${t.state === 'failed' ? 'failed' : ''}">
        <header><b>${t.title}</b><span>${escape(t.detail)}</span></header>
        ${t.state === 'failed' ? `<p class="error">${escape(clean(t.error))}</p>` : `<div class="meter ${t.state === 'run' && t.value === null ? 'waiting' : ''}" role="progressbar" aria-label="${t.title}" ${t.value === null ? '' : `aria-valuenow="${Math.round(t.value * 100)}"`}><i style="width:${t.state === 'done' ? 100 : Math.round((t.value ?? 0) * 100)}%"></i></div>`}
      </div>`).join(''),
    `<span class="spacer"></span>${cancellable ? '<button class="btn" id="stop">Cancelar descarga</button>' : ''}`,
  );
  on('stop', () => {
    say('Paro la descarga. Podrás terminarla desde VS Voxi, en Configuración › Componentes.', 'aviso');
    invoke('cancel');
  });
}

/** Botones tras un fallo. Si lo que estorba es la ventana de VS Voxi, ofrece cerrarla y seguir. */
async function offerRetry(retry) {
  const open = await invoke('is_window_open', { dir: choice.dir || status.dir }).catch(() => false);
  view.querySelector('.actions').innerHTML = `<button class="btn link" id="quit">Salir</button><span class="spacer"></span><button class="btn primary" id="again">${open ? 'Cerrar VS Voxi y seguir' : 'Reintentar'}</button>`;
  on('quit', close);
  on('again', async () => {
    $('again').disabled = true;
    if (open) await invoke('close_running', { dir: choice.dir || status.dir }).catch(() => {});
    retry();
  });
}

async function install() {
  steps(4, STEPS);
  busy = true;
  const ids = [...choice.modules].filter(id => !status.modules[id]);
  const clients = [...choice.clients];
  const tasks = [
    { id: 'app', title: 'VS Voxi', detail: 'Copiando…', value: 0, state: 'run' },
    ...(clients.length ? [{ id: 'mcp', title: 'Conexión MCP', detail: 'En espera', value: 0, state: 'wait' }] : []),
    ...ids.map(id => ({ id, title: NAME[id], detail: 'En espera', value: 0, state: 'wait' })),
  ];
  const task = id => tasks.find(t => t.id === id);
  let downloading = false;
  const offCopy = await listen('copia', e => {
    Object.assign(task('app'), { value: e.payload.done / e.payload.total, detail: `${size(e.payload.done)} de ${size(e.payload.total)}` });
    renderTasks(tasks, false);
  });
  const offModule = await listen('modulo', e => {
    const t = task(e.payload.id);
    if (!t) return;
    const d = e.payload;
    if (d.phase === 'download') Object.assign(t, { state: 'run', value: d.received / d.total, detail: `${gb(d.received)} de ${gb(d.total)}` });
    if (d.phase === 'extract') Object.assign(t, { state: 'run', value: null, detail: 'Descomprimiendo…' });
    if (d.phase === 'activate') Object.assign(t, { state: 'run', value: null, detail: 'Activando…' });
    if (d.phase === 'done') Object.assign(t, { state: 'done', value: 1, detail: 'Listo' });
    if (d.phase === 'error') Object.assign(t, { state: 'failed', detail: 'No se pudo', error: d.error });
    renderTasks(tasks, downloading);
  });
  say('¡Allá voy! Primero el programa, que es rápido.', 'procesando');
  renderTasks(tasks, false);
  try {
    await invoke('install_app', { options: { dir: choice.dir, desktop: choice.desktop, startMenu: choice.startMenu } });
    Object.assign(task('app'), { state: 'done', detail: 'Listo', value: 1 });
  } catch (e) {
    Object.assign(task('app'), { state: 'failed', error: errorText(e), detail: 'No se pudo' });
    offCopy(); offModule(); busy = false;
    say('Algo me ha frenado. Te explico qué ha pasado.', 'error');
    renderTasks(tasks, false);
    await offerRetry(install);
    return;
  }
  if (clients.length) {
    const t = task('mcp');
    Object.assign(t, { state: 'run', value: null, detail: 'Conectando…' });
    renderTasks(tasks, false);
    try {
      const results = await invoke('connect_mcp', { dir: choice.dir, targets: clients });
      const failed = results.filter(r => !r.ok);
      const names = results.filter(r => r.ok).map(r => status.clients.find(c => c.id === r.target)?.name).filter(Boolean);
      if (failed.length) Object.assign(t, { state: 'failed', detail: 'Incompleta', error: failed.map(r => `${status.clients.find(c => c.id === r.target)?.name}: ${r.error}`).join(' · ') });
      else Object.assign(t, { state: 'done', value: 1, detail: names.join(', ') });
    } catch (e) {
      Object.assign(t, { state: 'failed', detail: 'No se pudo', error: errorText(e) });
    }
    renderTasks(tasks, false);
  }
  let stopped = false;
  if (ids.length) {
    downloading = true;
    ids.forEach(id => Object.assign(task(id), { detail: 'Conectando con GitHub…', value: null, state: 'run' }));
    say(ids.includes('qwen') || ids.includes('melo') ? 'Ahora lo pesado. Tardará un rato: puedes ir a por un café.' : 'Ahora los componentes. Enseguida acabo.', 'procesando');
    renderTasks(tasks, true);
    try {
      const results = await invoke('install_modules', { dir: choice.dir, ids });
      for (const r of results) {
        const t = task(r.id);
        if (!t) continue;
        if (r.ok) Object.assign(t, { state: 'done', value: 1, detail: 'Listo' });
        else Object.assign(t, { state: 'failed', detail: 'No se pudo', error: r.error });
      }
    } catch (e) {
      const message = errorText(e);
      stopped = message === CANCELLED;
      ids.forEach(id => { const t = task(id); if (t.state !== 'done') Object.assign(t, stopped ? { state: 'wait', detail: 'Cancelado' } : { state: 'failed', detail: 'No se pudo', error: message }); });
    }
    downloading = false;
  }
  offCopy(); offModule(); busy = false;
  done(tasks, stopped);
}

function done(tasks, stopped) {
  steps(5, STEPS);
  const failed = tasks.filter(t => t.state === 'failed' || (t.id !== 'app' && t.state === 'wait'));
  if (failed.length) say('VS Voxi ya está listo. Lo que no he podido terminar lo tienes en Configuración › Componentes.', 'aviso');
  else say('¡Todo listo! Cuando quieras, empezamos a crear voces.', 'exito');
  screen(
    updating() ? 'VS Voxi está al día' : 'VS Voxi está instalado',
    failed.length ? '' : 'Lo encontrarás en el menú Inicio y en tus aplicaciones.',
    `${failed.map(t => `<div class="alert info"><b>${t.title}</b>: ${escape(t.error ? clean(t.error) : stopped ? 'descarga cancelada' : 'pendiente')}.${t.id === 'mcp' ? ' Puedes conectarlo desde VS Voxi, en Configuración › MCP.' : ' Puedes instalarlo desde VS Voxi, en Configuración › Componentes.'}</div>`).join('')}
     <ul class="list">${tasks.filter(t => t.state === 'done').map(t => `<li>${t.title} <span>${t.id === 'mcp' ? `conectado con ${escape(t.detail)}` : 'instalado'}</span></li>`).join('')}</ul>
     <label class="toggle"><input type="checkbox" class="check" id="open" ${choice.open ? 'checked' : ''} />Abrir VS Voxi ahora</label>
     <p class="note">Para desinstalarlo: Configuración de Windows › Aplicaciones › VS Voxi.</p>`,
    `<span class="spacer"></span><button class="btn primary" id="finish">Terminar</button>`,
  );
  on('open', e => { choice.open = e.target.checked; }, 'change');
  on('finish', async () => {
    if (choice.open) {
      try { await invoke('open_app', { dir: choice.dir }); } catch (e) { say(errorText(e), 'error'); return; }
    }
    close();
  });
}

// --- Desinstalar ---------------------------------------------------------------------------------

function goodbye() {
  steps(0, 3);
  $('bar-title').textContent = 'Desinstalación';
  say('¿Te vas? Recojo mis cosas, pero tus proyectos, voces y audios se quedan si quieres.', 'idle');
  const have = MODULES.filter(m => status.modules[m.id]);
  const items = [
    `<li>VS Voxi ${escape(status.installed ?? '')} <span>programa, FFmpeg y manual</span></li>`,
    ...have.map(m => `<li>${m.title} <span>componente</span></li>`),
    '<li>Conexión MCP <span>se quita de Claude y Codex</span></li>',
    '<li>Accesos directos <span>escritorio y menú Inicio</span></li>',
  ];
  const keep = !choice.deleteData;
  screen(
    'Desinstalar VS Voxi',
    `Se borrará de <b>${escape(status.dir)}</b>:`,
    `${status.running ? openNotice('desinstalarlo') : ''}
     <ul class="list">${items.join('')}
       ${status.userData ? `<li class="${keep ? 'keep' : ''}">Tus proyectos, voces y audios <span>${keep ? 'se quedan en la carpeta data' : 'se borrarán'}</span></li>` : ''}</ul>
     ${status.userData ? `<label class="toggle"><input type="checkbox" class="check" id="data" ${choice.deleteData ? 'checked' : ''} />Borrar también mis proyectos, voces y audios</label>` : ''}`,
    `<button class="btn link" id="cancel">Cancelar</button><span class="spacer"></span>${status.running ? '<button class="btn" id="shut">Cerrar VS Voxi</button>' : ''}<button class="btn danger primary" id="go" ${status.running ? 'disabled' : ''}>Desinstalar</button>`,
  );
  on('data', e => {
    choice.deleteData = e.target.checked;
    goodbye();
    if (choice.deleteData) say('¿Seguro? Si los borras no podré recuperarlos.', 'aviso');
  }, 'change');
  on('cancel', close);
  on('shut', () => shutDown(goodbye));
  on('go', () => remove());
}

async function remove() {
  steps(1, 3);
  busy = true;
  say('Recogiendo mis cosas…', 'procesando');
  const off = await listen('copia', e => {
    view.querySelector('.meter > i')?.setAttribute('style', `width:${Math.round((e.payload.done / e.payload.total) * 100)}%`);
  });
  screen('Desinstalando', '', '<div class="task"><header><b>Borrando VS Voxi</b></header><div class="meter" role="progressbar" aria-label="Desinstalando"><i style="width:0%"></i></div></div>', '<span class="spacer"></span>');
  try {
    await invoke('uninstall_app', { deleteData: choice.deleteData });
  } catch (e) {
    off(); busy = false;
    say('No he podido terminar. Te cuento por qué.', 'error');
    screen('No se pudo desinstalar', '', `<div class="alert">${escape(errorText(e))}</div>`, '');
    await offerRetry(remove);
    return;
  }
  off(); busy = false;
  steps(2, 3);
  say('Hecho. Si algún día vuelves, aquí estaré. ¡Hasta pronto!', 'durmiendo');
  screen(
    'VS Voxi se ha desinstalado',
    status.userData && !choice.deleteData ? `Tus proyectos, voces y audios siguen en <b>${escape(status.dir)}\\data</b>. Si vuelves a instalar VS Voxi en la misma carpeta, los encontrarás tal cual.` : 'Puedes volver a instalarlo cuando quieras.',
    '',
    '<span class="spacer"></span><button class="btn primary" id="finish">Cerrar</button>',
  );
  on('finish', close);
}

// --- Arranque ------------------------------------------------------------------------------------

async function start() {
  $('minimize').addEventListener('click', () => invoke('minimize'));
  $('close').addEventListener('click', () => {
    if (!busy) return close();
    say('Espera un momento, que estoy en mitad de algo. Si es una descarga, pulsa «Cancelar descarga».', 'aviso');
  });
  try {
    status = await invoke('status');
  } catch (e) {
    say('No consigo arrancar bien.', 'error');
    screen('Algo ha fallado', '', `<div class="alert">${escape(errorText(e))}</div>`, '<span class="spacer"></span><button class="btn" id="quit">Salir</button>');
    on('quit', close);
    return;
  }
  choice.dir = status.dir;
  checkPublished().then(found => { published = found; });
  if (status.installed !== null) Object.assign(choice, status.shortcuts);
  status.clients.filter(c => c.detected).forEach(c => choice.clients.add(c.id));
  if (status.mode === 'uninstall') goodbye();
  else welcome();
}

start();
