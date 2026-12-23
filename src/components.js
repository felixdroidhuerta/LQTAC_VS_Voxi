// Configuración → Componentes opcionales. La lógica vive en core/components.cjs (proceso principal).
(() => {
  if (!window.vsComponents) return;
  const list = document.querySelector('#components-list');
  const progress = document.querySelector('#components-progress');
  const fill = document.querySelector('#components-bar-fill');
  const progressText = document.querySelector('#components-progress-text');
  let release = null;
  const gb = bytes => (bytes / 1e9).toLocaleString('es-ES', { maximumFractionDigits: 1 }) + ' GB';
  const say = message => { const node = document.querySelector('#status-message'); if (node) node.textContent = message; };

  function render(status) {
    list.replaceChildren();
    for (const item of status.components) {
      const published = release?.components?.find(entry => entry.id === item.id);
      const card = document.createElement('div');
      card.className = 'component-card' + (item.installed ? ' installed' : '');
      const header = document.createElement('header');
      const title = document.createElement('strong'); title.textContent = item.title;
      const badge = document.createElement('span'); badge.className = 'component-badge';
      badge.textContent = item.installed ? (item.version ? 'INSTALADO · v' + item.version : 'INSTALADO') : 'NO INSTALADO';
      header.append(title, badge);
      const text = document.createElement('p');
      text.textContent = `${item.description} Descarga: ${published ? gb(published.size) : 'unos ' + item.approxSize}.`;
      const actions = document.createElement('div'); actions.className = 'component-actions';
      const install = document.createElement('button');
      install.className = item.installed ? 'secondary-button' : 'primary-button';
      install.textContent = item.installed ? (published && published.version !== item.version ? 'Actualizar' : 'Reinstalar') : 'Instalar';
      install.disabled = !!status.busy;
      install.onclick = () => run([item.id]);
      actions.append(install);
      if (item.installed) {
        const remove = document.createElement('button'); remove.className = 'secondary-button'; remove.textContent = 'Desinstalar';
        remove.disabled = !!status.busy;
        remove.onclick = async () => {
          const answer = await openProjectModal({ title: `Desinstalar ${item.title}`, message: 'Se borrarán sus archivos. Tus proyectos y perfiles se conservan.', showCancel: true, confirmText: 'Desinstalar' });
          if (!answer?.confirmed) return;
          try { render(await window.vsComponents.uninstall(item.id)); say(`${item.title} desinstalado.`); } catch (error) { say(error.message); }
        };
        actions.append(remove);
      }
      card.append(header, text, actions);
      list.append(card);
    }
  }

  async function refresh() { try { render(await window.vsComponents.status()); } catch (error) { say('No se pudo leer el estado de los componentes: ' + error.message); } }

  async function run(ids) {
    progress.hidden = false; fill.style.width = '0%'; progressText.textContent = 'Consultando GitHub…';
    try {
      const result = await window.vsComponents.install(ids);
      const failed = result.results.filter(item => !item.ok);
      say(failed.length ? 'No se pudo instalar: ' + failed.map(item => `${item.id} (${item.error})`).join('; ') : 'Componentes instalados correctamente.');
      render(result.status);
      window.refreshVoxiStatus?.();
    } catch (error) { say('Instalación de componentes: ' + error.message); await refresh(); }
    finally { progress.hidden = true; }
  }

  window.vsComponents.onProgress(data => {
    if (data.phase === 'download') { const pct = Math.round(data.received / data.total * 100); fill.style.width = pct + '%'; progressText.textContent = `${data.id}: descargando ${gb(data.received)} de ${gb(data.total)} (${pct} %)`; }
    else if (data.phase === 'extract') progressText.textContent = `${data.id}: descomprimiendo…`;
    else if (data.phase === 'activate') progressText.textContent = `${data.id}: activando…`;
    else if (data.phase === 'error') progressText.textContent = `${data.id}: ${data.error}`;
  });
  document.querySelector('#components-cancel').onclick = () => window.vsComponents.cancel();
  document.querySelector('#components-check').onclick = async () => {
    say('Buscando componentes publicados…');
    try {
      release = await window.vsComponents.check();
      say(release.available ? `Componentes disponibles: ${release.tag}${release.compatible ? '' : ' (necesitan una versión más nueva de VS Voxi)'}.` : release.reason);
    } catch (error) { say('No se pudo consultar GitHub: ' + error.message); }
    refresh();
  };
  window.refreshComponents = refresh;
  refresh();
})();
