'use strict';
// Prueba de humo de la interfaz con Electron real. Uso (Linux con Xvfb o Windows):
//   VS_VOXI_TEST_ENGINE=<LQTAC_VS con venv> VS_VOXI_SHOTS=<carpeta> electron test/ui-smoke.cjs
// Arranca la app completa, simula un llama-server, habla con Voxi y guarda capturas.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

const shots = process.env.VS_VOXI_SHOTS || fs.mkdtempSync(path.join(os.tmpdir(), 'vsvoxi-shots-'));
const data = fs.mkdtempSync(path.join(os.tmpdir(), 'vsvoxi-ui-'));
const voxiRoot = path.join(data, 'voxi-module');
fs.mkdirSync(path.join(voxiRoot, 'runtime'), { recursive: true }); fs.mkdirSync(path.join(voxiRoot, 'models'));
const fake = path.join(voxiRoot, 'runtime', 'llama-server.exe');
fs.writeFileSync(fake, `#!/bin/sh\nELECTRON_RUN_AS_NODE=1 exec "${process.execPath}" "${path.join(__dirname, 'fixtures', 'fake-llama-server.cjs')}" "$@"\n`); fs.chmodSync(fake, 0o755);
fs.writeFileSync(path.join(voxiRoot, 'models', 'fake.gguf'), '');
fs.writeFileSync(path.join(voxiRoot, 'voxi.json'), JSON.stringify({ version: '1.0.0', engine: 'simulado', runtime: 'runtime/llama-server.exe', model: 'models/fake.gguf' }));
process.env.LQTAC_VOICE_SOURCE_ROOT = process.env.VS_VOXI_TEST_ENGINE || '/tmp/engine';
process.env.LQTAC_VOICE_DATA_ROOT = path.join(data, 'data');
if (!process.env.VS_VOXI_NO_MODEL) process.env.VOXI_ROOT = voxiRoot; else process.env.VOXI_ROOT = path.join(data, 'sin-voxi');

const tone = path.join(data, 'voz_de_prueba.wav');
const ffmpeg = path.join(process.env.LQTAC_VOICE_SOURCE_ROOT, 'tools', 'ffmpeg', 'bin', 'ffmpeg.exe');
execFileSync(ffmpeg, ['-hide_banner', '-loglevel', 'error', '-f', 'lavfi', '-i', 'sine=frequency=330:duration=4', '-af', 'volume=6,apulsator=hz=1.5', '-ar', '22050', tone]);

const { app, BrowserWindow } = require('electron');
require('../main.cjs');
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
async function shot(win, name) { const image = await win.webContents.capturePage(); fs.writeFileSync(path.join(shots, name + '.png'), image.toPNG()); console.log('captura', name); }

app.whenReady().then(async () => {
  let win;
  for (let i = 0; i < 50 && !(win = BrowserWindow.getAllWindows()[0]); i++) await wait(100);
  win.setSize(1500, 940);
  await new Promise(resolve => win.webContents.once('did-finish-load', resolve));
  const js = code => win.webContents.executeJavaScript(code);
  try {
    await wait(1200);
    await js(`(async () => { const url = 'file://${tone}'; await loadAudioInEditor(${JSON.stringify(tone)}, url, 'Audio de prueba'); })()`);
    await wait(500);
    await shot(win, '01-generacion');
    await js(`showScreen('settings')`); await wait(600);
    await js(`document.querySelector('.tools-frame').scrollTop = 99999`); await wait(300);
    await shot(win, '02-componentes');
    await js(`showScreen('generation'); window.openVoxi()`); await wait(900);
    await shot(win, '03-voxi-saludo');
    await js(`document.querySelector('#voxi-input').value = '¿Cuánto dura el audio activo? Analízalo'; document.querySelector('#voxi-form').requestSubmit()`);
    for (let i = 0; i < 60 && !(await js(`!document.querySelector('#voxi-input').disabled && document.querySelectorAll('#voxi-log .bot').length >= 2`)); i++) await wait(250);
    await wait(400);
    await shot(win, '04-voxi-analiza');
    await js(`document.querySelector('#voxi-input').value = 'Convierte el audio activo a WAV de 16 kHz'; document.querySelector('#voxi-form').requestSubmit()`);
    for (let i = 0; i < 60 && !(await js(`!!document.querySelector('.voxi-card')`)); i++) await wait(250);
    await wait(500);
    await shot(win, '05-voxi-permiso');
    await js(`document.querySelector('.voxi-card .primary-button').click()`);
    for (let i = 0; i < 60 && !(await js(`!!document.querySelector('.voxi-audio')`)); i++) await wait(250);
    await wait(2800);
    await shot(win, '06-voxi-hecho');
    const log = await js(`[...document.querySelectorAll('#voxi-log > *')].map(n => n.className + ': ' + n.textContent.trim()).join('\\n')`);
    console.log(log);
    const ok = await js(`document.querySelectorAll('.voxi-audio').length === 1 && document.querySelector('.voxi-audio span').textContent.includes('voxi_16k') && !document.querySelector('.voxi-card')`);
    console.log(ok ? 'UI OK' : 'UI FALLO');
    app.exit(ok ? 0 : 1);
  } catch (error) { console.error(error); app.exit(1); }
});
