/* Voxi con las mismas láminas y la misma coreografía que en VS Voxi (src/voxi.js): cada gesto se hace
   una vez y se queda en su pose final; solo trabajar y hablar se repiten mientras duran. */
const Voxi = (() => {
  const CHOREO = {
    idle: { intro: [0], hold: 0 },
    escuchando: { intro: [0, 1, 2], ms: 200, hold: 2 },
    pensando: { intro: [0, 1, 2, 3], ms: 240, hold: 3 },
    procesando: { intro: [0, 1], ms: 170, loop: [1, 2, 3, 2], loopMs: 200 },
    hablando: { loop: [0, 1, 2, 3, 2, 1], loopMs: 140 },
    exito: { intro: [0, 1, 2, 3], ms: 200, hold: 3 },
    aviso: { intro: [0, 1, 2, 3], ms: 150, hold: 3 },
    error: { intro: [0, 1, 2, 3], ms: 220, hold: 3 },
    durmiendo: { intro: [0, 1, 2, 3], ms: 320, hold: 3 },
  };
  for (const name of Object.keys(CHOREO)) new Image().src = `./assets/voxi/${name}.webp`;
  const host = document.getElementById('voxi');
  const reduced = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  let timers = [], current = null;
  const clear = () => { timers.forEach(clearTimeout); timers = []; };
  const later = (fn, ms) => timers.push(setTimeout(fn, ms));
  const frame = (name, i) => { host.style.backgroundImage = `url(./assets/voxi/${name}.webp)`; host.style.backgroundPosition = `${i * 100 / 3}% 0`; };
  function play(name) {
    const c = CHOREO[name] || CHOREO.idle;
    clear();
    current = name;
    host.dataset.state = name;
    host.innerHTML = name === 'durmiendo' ? '<span class="z"><b>Z</b><b>z</b><b>z</b></span>' : '';
    if (reduced()) { frame(name, c.hold ?? (c.loop ? c.loop[0] : 0)); return; }
    const intro = c.intro || [];
    let i = 0;
    const step = () => {
      if (i < intro.length) { frame(name, intro[i++]); later(step, c.ms || 200); return; }
      if (c.loop) { let j = 0; const loop = () => { frame(name, c.loop[j++ % c.loop.length]); later(loop, c.loopMs); }; loop(); return; }
      frame(name, c.hold);
    };
    step();
  }
  /** Habla un rato (según la longitud del texto) y termina en `after`. */
  function speak(text, after = 'idle') {
    play('hablando');
    const ms = Math.min(4200, 900 + text.length * 28);
    timers.push(setTimeout(() => play(after), ms));
  }
  return { play, speak, get state() { return current; } };
})();
