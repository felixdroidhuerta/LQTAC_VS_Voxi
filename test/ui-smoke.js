// Prueba de humo de la interfaz (solo compilación de desarrollo): VSVOXI_SMOKE=test/ui-smoke.js VSVOXI_TONE=<wav>.
// Recorre la app y deja en document.title el paso actual; test/ui-smoke.sh hace las capturas.
(async () => {
  const wait = ms => new Promise(r => setTimeout(r, ms));
  const until = async (test, ms = 15000) => { const end = Date.now() + ms; while (Date.now() < end) { if (test()) return true; await wait(200); } return false; };
  const step = async name => { document.title = 'SMOKE:' + name; await wait(700); await window.__TAURI__.core.invoke('api', { op: 'test:shot', payload: name }).catch(() => {}); };
  const tone = window.__VSVOXI_TONE__;
  try {
    await loadAudioInEditor(tone, window.voiceStudio.toUrl(tone), 'Audio de prueba');
    await wait(1500); const playerOk = await new Promise(r => { const a = document.querySelector('#audio-player'); if (a.readyState >= 1) return r(true); a.onloadedmetadata = () => r(true); a.onerror = () => r(false); setTimeout(() => r(a.readyState >= 1), 4000); });
    await step('01-generacion');
    showScreen('settings'); await wait(400); document.querySelector('.tools-frame').scrollTop = 99999;
    await step('02-componentes');
    showScreen('generation'); window.openVoxi();
    await wait(1500); await step('03-voxi-saludo');
    document.querySelector('#voxi-input').value = '¿Cuánto dura el audio activo? Analízalo'; document.querySelector('#voxi-form').requestSubmit();
    await until(() => document.querySelectorAll('#voxi-log .bot').length >= 2 && !document.querySelector('#voxi-input').disabled);
    await wait(1200); await step('04-voxi-analiza');
    document.querySelector('#voxi-input').value = 'Convierte el audio activo a WAV de 16 kHz'; document.querySelector('#voxi-form').requestSubmit();
    await until(() => !!document.querySelector('.voxi-card'));
    await step('05-voxi-permiso');
    document.querySelector('.voxi-card .primary-button').click();
    await until(() => !!document.querySelector('.voxi-audio'));
    await wait(600);
    await wait(1800); await step('06-voxi-hecho');
    const ok = playerOk && document.querySelectorAll('.voxi-audio').length === 1 && document.querySelector('.voxi-audio span').textContent.includes('voxi_16k');
    await step(ok ? 'OK' : 'FALLO');
  } catch (error) { await step('ERROR'); console.error(error); }
})();
