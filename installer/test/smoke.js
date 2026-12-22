// Recorrido automático del instalador (solo en desarrollo): VSVOXI_SETUP_SMOKE=installer/test/smoke.js
(async () => {
  const { invoke } = window.__TAURI__.core;
  const wait = ms => new Promise(r => setTimeout(r, ms));
  const log = text => invoke('test_log', { text: String(text) });
  const shot = async name => { await wait(900); await invoke('test_shot', { name }); };
  const click = async id => { const b = document.getElementById(id); if (!b) throw new Error('falta #' + id); b.click(); await wait(500); };
  const until = async (test, ms = 60000) => { const end = Date.now() + ms; while (!test()) { if (Date.now() > end) throw new Error('tiempo agotado'); await wait(300); } };
  try {
    const mode = (await invoke('status')).mode;
    if (mode === 'uninstall') {
      await wait(2500);
      await shot('u1-despedida');
      // smoke.sh deja VS Voxi en marcha sin ventana, como hacen Claude y Codex.
      if (!document.getElementById('go').disabled) throw new Error('no ha visto que VS Voxi está en marcha');
      await click('shut'); await until(() => !document.getElementById('go').disabled, 20000);
      await shot('u1b-cerrado');
      document.getElementById('data')?.click(); await wait(400);
      await shot('u2-borrar-datos');
      document.getElementById('data')?.click(); await wait(400);
      await click('go');
      await until(() => document.querySelector('h1')?.textContent.includes('desinstalado') || document.querySelector('h1')?.textContent.includes('No se pudo'));
      await shot('u3-fin');
      await log('FIN ' + document.querySelector('h1').textContent);
      return;
    }
    await wait(2500);
    await shot('1-bienvenida');
    await click('next');
    await wait(800);
    await shot('2-carpeta');
    await click('next');
    document.querySelector('input[data-module="stt"]').click(); await wait(400);
    document.querySelector('input[data-module="voxi"]').click(); await wait(400);
    await shot('3-componentes');
    await click('next');
    await shot('4-conexiones');
    await click('next');
    await wait(300);
    await shot('5-instalando');
    await until(() => document.querySelector('h1')?.textContent.includes('instalado') || document.querySelector('h1')?.textContent.includes('al día'), 120000);
    await shot('6-listo');
    await log('FIN ' + document.querySelector('h1').textContent + ' | ' + document.querySelector('.content').innerText.replace(/\s+/g, ' '));
  } catch (e) { await log('ERROR ' + e.message); await shot('error'); }
})();
