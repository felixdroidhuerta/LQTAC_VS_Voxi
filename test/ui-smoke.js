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
    // Editor: reproducir desde el cursor, pausar y parar, saltar recortes, partes, efectos, IDTAG y proyecto.
    const $1 = q => document.querySelector(q); const checks = [];
    const check = (name, value) => { checks.push([name, !!value]); if (!value) console.error('FALLO', name); };
    const click = async (q, ms = 300) => { $1(q).click(); await wait(ms); };
    const applied = async previous => until(() => currentAudioPath !== previous && !$1('#apply-edit').disabled);
    addAudioTake({ path: tone }, { name: 'Original' }); focusEditor('effects'); await wait(400);
    seekTo(2); await click('#play-toggle', 0); await until(() => audioPlayer.currentTime > 2.1, 3000); check(`reproduce desde el cursor (${audioPlayer.currentTime.toFixed(2)} s)`, audioPlayer.currentTime > 2.1 && audioPlayer.currentTime < 3.5);
    await click('#play-toggle'); const paused = audioPlayer.currentTime; await wait(300); check('pausa', audioPlayer.paused && Math.abs(audioPlayer.currentTime - paused) < .05 && paused > 2);
    await click('#play-stop'); check('para y vuelve al principio', audioPlayer.paused && audioPlayer.currentTime < .05);
    cutSegments = [[.5, 3]]; redrawWaveforms(); seekTo(.2); let inside = 0; const probe = setInterval(() => { if (audioPlayer.currentTime > .65 && audioPlayer.currentTime < 2.9) inside++; }, 20);
    await click('#play-toggle', 0); for (let i = 0; i < 60 && audioPlayer.currentTime < 2.95; i++) await wait(50); clearInterval(probe); check('salta el recorte', inside === 0 && audioPlayer.currentTime >= 2.95); await click('#play-stop');
    let before = currentAudioPath; await click('#apply-edit', 0); await applied(before); await wait(300);
    check('el recorte se elimina', Math.abs(waveformDuration - 1.5) < .15 && !cutSegments.length);
    cursorSeconds = .7; splitAtCursor(); seekTo(0); await click('#play-toggle', 1200); check('se para al final de la parte', audioPlayer.paused && Math.abs(cursorSeconds - .7) < .05);
    await step('01b-dividir');
    before = currentAudioPath; await click('#make-parts', 0); await until(() => currentAudioPath !== before && !$1('#make-parts').disabled); await wait(300);
    check('partes en la lista de tomas', document.querySelectorAll('.take-row').length === 4 && Math.abs(waveformDuration - .7) < .15);
    document.querySelectorAll('.take-name')[0].click(); await until(() => Math.abs(waveformDuration - 4) < .1); check('abre otra toma', currentAudioPath === tone);
    const preset = async value => { const s = $1('#effect-preset'); s.value = value; s.dispatchEvent(new Event('change')); await wait(50); };
    const boxes = () => ['radio', 'echo', 'robot', 'crusher'].filter(k => $1(`#fx-${k}-enabled`).checked).join();
    await preset('echo'); await preset('robot'); check('un preset sustituye al anterior', boxes() === 'robot'); await click('#play-toggle', 300); await step('01c-efectos'); await click('#play-stop'); await preset('none'); check('sin efecto', boxes() === '');
    before = currentAudioPath; const mp3 = await window.voiceStudio.renderAudio({ input_path: tone, name: 'para_etiquetar' }); await loadAudioInEditor(mp3.path, mp3.url, 'MP3'); addAudioTake(mp3, { name: 'MP3' });
    const takes = currentProject.takes.length; await click('[data-editor-tab="idtag"]', 600); $1('#tag-title').value = 'Título de prueba'; await click('#idtag-run', 0); await until(() => !$1('#idtag-run').disabled);
    const tags = (await window.voiceStudio.readIdTags(mp3.path)).tags; check('IDTAG en el mismo archivo', tags.title === 'Título de prueba' && currentAudioPath === mp3.path && currentProject.takes.length === takes); await step('01d-idtag');
    $1('#project-name-input').value = 'Prueba de guardado'; currentProject.takes.push({ id: 'take_099', name: 'Perdida', _source_path: '/no/existe.mp3' }); await click('#save-project', 0); await until(() => !$1('#project-modal').hidden);
    check('guarda el proyecto', $1('#project-modal-title').textContent === 'Guardado correcto' && $1('#project-modal-message').textContent.includes('Perdida')); await step('01e-guardado'); await click('#project-modal-confirm');
    $1('#project-name-input').value = 'Otro nombre'; await click('#save-project', 0); await until(() => !$1('#project-modal').hidden); check('guarda con otro nombre', currentProjectFilePath.endsWith('Otro_nombre.tacvs') || currentProjectFilePath.endsWith('Otro nombre.tacvs')); await click('#project-modal-confirm');
    // Guardar otra vez no pregunta; volver a escribir un nombre que ya existe, sí, también tras «Nuevo». Cancelar no borra.
    const modal = async (q, answer) => { await click(q, 0); await until(() => !$1('#project-modal').hidden, 4000); const title = $1('#project-modal-title').textContent; await click(answer); return title; };
    const typeName = name => { $1('#project-name-input').value = name; $1('#project-name-input').dispatchEvent(new Event('input')); };
    const again = await modal('#save-project', '#project-modal-confirm'); typeName('Otro nombre'); const same = await modal('#save-project', '#project-modal-cancel');
    await click('#new-project', 600); typeName('Otro nombre'); const repeated = await modal('#save-project', '#project-modal-cancel'); check(`pregunta si el nombre ya existe (${again} · ${same} · ${repeated})`, again === 'Guardado correcto' && same === 'Proyecto ya existente' && repeated === same);
    showScreen('projects'); await refreshProjects(); const saved = document.querySelectorAll('.project-row').length; const asked = await modal('.project-row .danger', '#project-modal-cancel'); await refreshProjects(); check('cancelar no borra el proyecto', asked === 'Borrar proyecto' && saved === 2 && document.querySelectorAll('.project-row').length === 2);
    await modal('.project-row .danger', '#project-modal-confirm'); await until(() => document.querySelectorAll('.project-row').length === 1, 4000); check('borrar lo borra', document.querySelectorAll('.project-row').length === 1);
    const pair = window.__VSVOXI_TONE__.replace('voz_de_prueba', 'dos_canales'); await loadAudioInEditor(pair, window.voiceStudio.toUrl(pair), 'Dos canales'); focusEditor('effects'); await wait(400); check('dos ondas en estéreo', waveformChannels.length === 2 && $1('#waveform-info').textContent.includes('2 canales')); await step('01j-dos-canales');
    await loadAudioInEditor(tone, window.voiceStudio.toUrl(tone), 'Audio de prueba');
    focusEditor('effects'); await setZoom(1.25); await wait(400); await step('01f-zoom'); check('zoom', $1('#zoom-reset').textContent === '125 %'); await setZoom(1.5); await wait(400); await step('01g-zoom150'); showScreen('generation'); await wait(300); await step('01h-generacion150'); check('sin desbordar al 150 %', document.documentElement.scrollWidth <= innerWidth && $1('.content').scrollWidth <= $1('.content').clientWidth + 1); await setZoom(2); await wait(300); await step('01i-zoom200'); await setZoom(1);
    // Volumen y silencios: marcar, fundidos, igualar y aplicar; lo que se oye tiene que ser lo que se guarda.
    const pauses = tone.replace('voz_de_prueba', 'pausas'); await loadAudioInEditor(pauses, window.voiceStudio.toUrl(pauses), 'Con pausas'); focusEditor('levels'); await until(() => measuredLoudness !== null, 5000);
    const set = (id, value, name = 'input') => { const field = $1(`#${id}`); field.value = value; field.dispatchEvent(new Event(name)); };
    await click('#silence-find', 0); await until(() => cutSegments.length === 2 && !$1('#silence-find').disabled); await click('#silence-find', 0); await wait(100); await until(() => !$1('#silence-find').disabled); check(`marca los silencios una sola vez (${JSON.stringify(cutSegments)})`, cutSegments.length === 2);
    set('fade-in', 1); set('fade-out', 2); set('level-target', '-16', 'change'); check(`mide el volumen (${$1('#level-now').textContent})`, $1('#level-now').textContent.includes('subirá'));
    check('el fundido cuenta sin los recortes', Math.abs(fadeLevel(cutSegments[0][1] + .5, levelConfig()) - .5) < .02 && fadeLevel(7, levelConfig()) < .02 && fadeLevel(2.5, levelConfig()) === 1); $1('.tools-frame').scrollTop = 420; await step('01k-volumen-silencios'); $1('.tools-frame').scrollTop = 0;
    seekTo(2); await click('#play-toggle', 300); const heard = endGain?.gain.value, due = 10 ** ((-16 - measuredLoudness) / 20) * fadeLevel(audioPlayer.currentTime, levelConfig()); await click('#play-stop'); check(`se oye igualado y con fundido (${heard} de ${due})`, heard > .02 && Math.abs(heard - due) < .15);
    const quiet = measuredLoudness; before = currentAudioPath; const payload = editPayload(); await click('#apply-edit', 0); await applied(before); await wait(300); measuredLoudness = null; await measureLoudness();
    check(`aplica silencios, fundidos y volumen (${waveformDuration} s, de ${quiet} a ${measuredLoudness} LUFS)`, payload.cuts.length === 0 && payload.silence.where === 'all' && Math.abs(waveformDuration - 4.3) < .15 && measuredLoudness > quiet + 2 && !cutSegments.length && $1('#fade-in').value === '0' && $1('#level-target').value === '');
    fusionFiles = [tone, pauses]; set('fusion-cross', 1); set('fusion-lufs', '-16', 'change'); await click('[data-editor-tab="fusion"]'); await step('01l-fusion'); before = currentAudioPath; await click('#fusion-run', 0); await until(() => currentAudioPath !== before); await wait(400); check(`fusión con fundido (${waveformDuration} s)`, Math.abs(waveformDuration - 10) < .2); fusionFiles = [];
    await loadAudioInEditor(tone, window.voiceStudio.toUrl(tone), 'Audio de prueba'); showScreen('generation');
    const failed = checks.filter(([, ok]) => !ok).map(([name]) => name); await window.__TAURI__.core.invoke('api', { op: 'test:log', payload: `${checks.length - failed.length}/${checks.length} comprobaciones del editor. ${failed.length ? 'FALLAN: ' + failed.join('; ') : ''}` });
    for (const name of ['clone', 'stt', 'projects', 'editor', 'generation']) { showScreen(name); await wait(200); await step('10-' + name); }
    showScreen('editor'); document.querySelector('[data-editor-tab="idtag"]').click(); document.querySelector('.tools-frame').scrollTop = 99999; await step('11-idtag');
    await loadAudioInEditor(tone, window.voiceStudio.toUrl(tone), 'Audio de prueba');
    showScreen('settings'); await wait(400); document.querySelector('.tools-frame').scrollTop = 99999;
    await step('02-componentes');
    showScreen('generation'); window.openVoxi();
    await wait(1500); await step('03-voxi-saludo');
    document.querySelector('#voxi-input').value = '¿Cuánto dura el audio activo? Analízalo'; document.querySelector('#voxi-form').requestSubmit();
    await until(() => document.querySelectorAll('#voxi-log .bot').length >= 2 && document.querySelector('#voxi-form [type="submit"]').textContent === 'Enviar');
    await wait(1200); await step('04-voxi-analiza');
    document.querySelector('#voxi-input').value = 'Convierte el audio activo a WAV de 16 kHz'; document.querySelector('#voxi-form').requestSubmit();
    await until(() => !!document.querySelector('.voxi-card'));
    await step('05-voxi-permiso');
    document.querySelector('.voxi-card .primary-button').click();
    await until(() => !!document.querySelector('.voxi-audio'));
    await wait(600);
    await wait(1800); await step('06-voxi-hecho');
    // Procesos: enseñarlo en el chat, repasarlo, guardarlo y ejecutarlo sobre el audio activo.
    const ask = async text => { document.querySelector('#voxi-input').value = text; document.querySelector('#voxi-form').requestSubmit(); };
    const box = document.querySelector('.voxi-process-dialog'); await ask('Cuando te diga aviso centralita: quita los primeros 1,5 segundos, ponle efecto radio y pásalo a WAV 8 kHz'); await until(() => box.open); await step('08-voxi-proceso');
    const understood = box.querySelectorAll('.voxi-steps li').length; box.querySelector('[data-save]').click(); await until(() => box.querySelectorAll('.voxi-memory-item').length === 1); await step('08b-voxi-procesos'); box.querySelector('.voxi-memory-item .primary-button').click();
    await until(() => !!document.querySelector('.voxi-card')); await step('08c-voxi-proceso-permiso'); document.querySelector('.voxi-card .primary-button').click(); await until(() => [...document.querySelectorAll('#voxi-log .bot')].some(b => b.textContent.includes('3 pasos hechos'))); await step('08d-voxi-proceso-hecho');
    const processOk = understood === 3 && document.querySelectorAll('.voxi-audio').length === 2; if (!processOk) await window.__TAURI__.core.invoke('api', { op: 'test:log', payload: `FALLA procesos: ${understood} pasos` });
    // Adjuntos: arrastrar un audio y un archivo que no lo es, pedir un perfil y hacer algo con el adjunto.
    const folder = tone.slice(0, -'voz_de_prueba.wav'.length), drop = paths => window.__TAURI__.event.emit('tauri://drag-drop', { paths, position: { x: 0, y: 0 } }), bots = () => [...document.querySelectorAll('#voxi-log .bot')].map(b => b.textContent);
    await drop([folder + 'marta_muestra.wav', folder + 'notas.txt']); await until(() => document.querySelectorAll('.voxi-file').length === 1); await wait(500); await step('09-voxi-adjunto');
    const rejected = [...document.querySelectorAll('#voxi-log .note')].some(n => n.textContent.includes('notas.txt'));
    await ask('Crea un perfil de voz con este audio'); await until(() => bots().some(t => t.includes('hace falta la transcripción')));
    await ask('aviso centralita'); await until(() => !!document.querySelector('.voxi-card')); document.querySelector('.voxi-card .primary-button').click(); await until(() => bots().filter(t => t.includes('3 pasos hechos')).length === 2); await step('09b-voxi-adjunto-hecho');
    // Un proceso que parte del audio adjunto y crea un perfil: se entiende en el chat y se comprueba antes de empezar.
    await ask('Cuando te diga voz nueva: usa el audio que adjunte y crea un perfil de voz'); await until(() => box.open); const kinds = [...box.querySelectorAll('.voxi-steps li')].map(li => li.querySelector('select').value).join(); await step('09c-voxi-proceso-audio');
    box.querySelector('[data-save]').click(); await until(() => box.querySelectorAll('.voxi-memory-item').length === 2); [...box.querySelectorAll('.voxi-memory-item')].find(i => i.textContent.includes('voz nueva')).querySelector('.primary-button').click();
    await until(() => !!document.querySelector('.voxi-card')); const proposed = document.querySelector('.voxi-rename input')?.value; await step('09d-voxi-proceso-perfil'); document.querySelector('.voxi-card .primary-button').click(); await until(() => bots().some(t => t.includes('necesita la transcripción')));
    if (kinds !== 'audio,profile' || proposed !== 'Marta muestra') await window.__TAURI__.core.invoke('api', { op: 'test:log', payload: `FALLA audio en procesos: ${kinds} ${proposed}` });
    document.querySelector('.voxi-file button').click(); const filesOk = rejected && !document.querySelector('.voxi-file') && document.querySelector('#voxi-files').hidden; if (!filesOk) await window.__TAURI__.core.invoke('api', { op: 'test:log', payload: 'FALLA adjuntos' });
    // «Te lo enseño»: no entiende la expresión, toma nota de lo que se hace en el editor y la apunta en el vocabulario.
    await ask('déjamelo niquelado'); await until(() => !!document.querySelector('.voxi-teach button')); await step('10-voxi-pregunta'); document.querySelector('.voxi-teach button').click(); await until(() => !!document.querySelector('.voxi-watch'));
    await preset('warm'); before = currentAudioPath; await click('#apply-edit', 0); await applied(before); await until(() => !!document.querySelector('.voxi-watch li')); await step('10b-voxi-toma-nota'); document.querySelector('.voxi-watch .primary-button').click();
    await until(() => !!document.querySelector('.voxi-lesson')); await step('10c-voxi-lo-apunta'); const taughtText = document.querySelector('.voxi-lesson p')?.textContent; document.querySelector('.voxi-lesson .primary-button').click(); await until(() => !document.querySelector('.voxi-lesson'));
    check(`aprende lo que se le enseña (${taughtText})`, taughtText === '¿Lo apunto? «déjamelo niquelado» significa «pon efecto cálida».');
    await ask('déjamelo niquelado'); await until(() => !!document.querySelector('.voxi-card')); check('lo entiende a la siguiente', document.querySelector('.voxi-card p')?.textContent.includes('efecto cálida')); document.querySelector('.voxi-card .secondary-button').click(); await wait(600);
    // Ecualizador, ajustes del efecto y dividir en un proceso: llegan a sus campos y se guardan.
    await ask('Cuando te diga voz de tele: sube los graves 4 dB y baja los agudos 2 dB, ponle eco al 40 por ciento, divídelo por la mitad y une los audios'); await until(() => box.open); const rows = [...box.querySelectorAll('.voxi-steps li')], value = (row, q) => rows[row]?.querySelector(q)?.value;
    check(`el ecualizador se edita (${rows.map(li => li.querySelector('select').value)})`, rows.length === 4 && value(0, 'select') === 'eq' && rows[0].querySelector('.voxi-step-bands input').value === '4' && [...rows[0].querySelectorAll('.voxi-step-bands input')][7].value === '-2' && value(1, 'input') === '40' && value(2, 'input') === '2 partes' && value(3, 'select') === 'merge'); await step('10d-voxi-ecualizador');
    box.querySelector('[data-back]').click(); box.querySelector('[data-close]').click();
    // Lo aprendido: la conversión aprobada, una nota dicha en el chat, y borrar ambas.
    document.querySelector('#voxi-input').value = 'Cuando te diga la de siempre me refiero a Álvaro'; document.querySelector('#voxi-form').requestSubmit(); await until(() => [...document.querySelectorAll('#voxi-log .bot')].some(b => b.textContent.startsWith('Apuntado')));
    document.querySelector('#voxi-memory').click(); await wait(600); await step('07-voxi-aprendido'); const items = () => document.querySelectorAll('.voxi-memory-dialog .voxi-memory-item').length; const learned = items();
    document.querySelector('.voxi-memory-dialog .voxi-memory-item .icon-button').click(); await wait(400); const one = items(); const clear = document.querySelector('.voxi-memory-dialog [data-clear]'); clear.click(); clear.click(); await wait(400); const word = items(); document.querySelector('.voxi-memory-dialog .voxi-memory-item .icon-button').click(); await wait(400); const memoryOk = learned === 3 && one === 2 && word === 1 && items() === 0; document.querySelector('.voxi-memory-dialog [data-close]').click();
    if (!memoryOk) await window.__TAURI__.core.invoke('api', { op: 'test:log', payload: `FALLA lo aprendido: ${learned}/${one}/${items()}` });
    // Una imagen adjunta es la carátula; varias locuciones van en una sola tarjeta. Aquí solo se mira el permiso.
    const card = async text => { await ask(text); await until(() => !!document.querySelector('.voxi-card')); const said = document.querySelector('.voxi-card p')?.textContent || ''; await step(`12-${text.slice(0, 5)}`); document.querySelector('.voxi-card .secondary-button').click(); await wait(500); return said; };
    await drop([folder + 'marta_muestra.wav', folder + 'caratula.jpg']); await until(() => document.querySelectorAll('.voxi-file').length === 2); check('adjunta una imagen', [...document.querySelectorAll('.voxi-file small')].some(n => n.textContent === 'imagen'));
    const coverText = await card('ponle esta carátula'); check(`carátula (${coverText})`, coverText.includes('Convertir a MP3') && coverText.includes('caratula.jpg'));
    document.querySelectorAll('.voxi-file button').forEach(() => document.querySelector('.voxi-file button').click());
    const batchText = await card('genera «Uno» y «Dos» con Elvira'); check(`varias locuciones (${batchText})`, batchText.startsWith('Generar 2 locuciones con Elvira'));
    // Proyectos desde el chat: guardar con nombre, empezar otro y volver a abrirlo.
    const row = text => until(() => [...document.querySelectorAll('#voxi-log .tool')].some(n => n.textContent.includes(text)), 6000);
    const kept = currentProject.takes.length; await ask('guarda el proyecto como Desde Voxi'); await row('Proyecto «Desde Voxi» guardado'); check('guarda el proyecto desde el chat', /Desde.Voxi\.tacvs$/.test(currentProjectFilePath || '') && $1('#project-name-input').value === 'Desde Voxi');
    await ask('empieza un proyecto nuevo'); await row('Proyecto nuevo.'); const empty = currentProject.takes.length;
    await ask('abre el proyecto Desde Voxi'); await row('Proyecto «Desde Voxi» abierto'); await wait(500); check(`abre el proyecto desde el chat (${kept} · ${empty} · ${currentProject.takes.length})`, kept > 0 && empty === 0 && currentProject.takes.length === kept); await step('12b-voxi-proyectos');
    // El cuadro de texto no se bloquea: ni mientras el modelo piensa ni con una tarjeta sin contestar.
    const field = $1('#voxi-input'), send = $1('#voxi-form [type="submit"]'), free = () => until(() => send.textContent === 'Enviar', 8000);
    await free(); await ask('¿Por qué se cuelga?'); await wait(1500); field.value = 'sigo escribiendo'; await ask('sigo escribiendo'); check(`se puede escribir mientras trabaja (${field.placeholder})`, !field.disabled && send.textContent === 'Parar' && field.value === 'sigo escribiendo' && /\d+ s$/.test(field.placeholder)); await step('13-voxi-parar');
    send.click(); await until(() => bots().at(-1) === 'Vale, lo dejo.', 4000); check('se puede parar', bots().at(-1) === 'Vale, lo dejo.' && await free() && field.value === 'sigo escribiendo');
    await ask('ponle efecto radio'); await until(() => !!$1('.voxi-card')); await free(); check(`con una tarjeta se puede escribir (${field.placeholder})`, !field.disabled && document.activeElement === field); await step('13b-voxi-tarjeta');
    const talk = bots().length; await ask('¿Qué motores tengo?'); await until(() => bots().length > talk); await free(); check('pedir otra cosa retira la tarjeta', !$1('.voxi-card') && [...document.querySelectorAll('#voxi-log .tool')].some(n => n.textContent.startsWith('Sin hacer: ')));
    await ask('ponle efecto radio'); await until(() => !!$1('.voxi-card')); await free(); await ask('no'); await until(() => bots().at(-1).startsWith('Vale, no lo hago')); await free(); check('contesta a la tarjeta escribiendo', !$1('.voxi-card') && bots().at(-1).startsWith('Vale, no lo hago'));
    const ok = processOk && filesOk && memoryOk && playerOk && checks.every(([, value]) => value) && document.querySelectorAll('.voxi-audio').length === 3 && document.querySelector('.voxi-audio span').textContent.includes('voz_de_prueba_convertido');
    if (!ok) await window.__TAURI__.core.invoke('api', { op: 'test:log', payload: `FALLA el final: ${[processOk, filesOk, memoryOk, playerOk]} ${checks.filter(([, value]) => !value).map(([name]) => name)} · ${[...document.querySelectorAll('.voxi-audio span')].map(span => span.textContent)}` });
    await step(ok ? 'OK' : 'FALLO');
  } catch (error) { await window.__TAURI__.core.invoke('api', { op: 'test:log', payload: String(error?.stack || error) }).catch(() => {}); await step('ERROR'); console.error(error); }
})();
