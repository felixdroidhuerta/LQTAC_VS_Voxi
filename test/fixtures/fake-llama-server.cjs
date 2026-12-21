#!/usr/bin/env node
'use strict';
// llama-server simulado para la prueba de interfaz (test/ui-smoke.cjs): responde a /health y a
// /v1/chat/completions con llamadas a herramientas previsibles, sin modelo real.
const http = require('node:http');
const port = Number(process.argv[process.argv.indexOf('--port') + 1]);
http.createServer((request, response) => {
  if (request.url === '/health') return response.end(JSON.stringify({ status: 'ok' }));
  let body = '';
  request.on('data', chunk => { body += chunk; });
  request.on('end', () => {
    const { messages } = JSON.parse(body);
    const last = messages.at(-1);
    const user = [...messages].reverse().find(m => m.role === 'user')?.content || '';
    const audio = (user.match(/audio activo = (.+?)(?: · |$)/m) || [])[1];
    let message;
    if (last.role === 'tool') {
      const duration = (last.content.match(/"duration":\s*([\d.]+)/) || [])[1];
      message = { role: 'assistant', content: /convert/i.test(messages.at(-2)?.tool_calls?.[0]?.function?.name || '') ? 'Listo: lo he convertido a WAV de 16 kHz. Lo tienes abajo para escucharlo o abrirlo en el editor.' : `El audio activo dura ${Number(duration).toFixed(1)} segundos y tiene buena señal.` };
    } else if (/convierte/i.test(user) && audio) {
      message = { role: 'assistant', content: '', tool_calls: [{ id: 'call_conv', type: 'function', function: { name: 'voice_convert_audio', arguments: JSON.stringify({ input_path: audio, profile: 'wav_16k', name: 'voxi_16k' }) } }] };
    } else if (/analiza|dura/i.test(user) && audio) {
      message = { role: 'assistant', content: '', tool_calls: [{ id: 'call_an', type: 'function', function: { name: 'voice_analyze_audio', arguments: JSON.stringify({ path: audio }) } }] };
    } else message = { role: 'assistant', content: '¡Hola! Soy Voxi.' };
    response.setHeader('Content-Type', 'application/json');
    response.end(JSON.stringify({ choices: [{ message }] }));
  });
}).listen(port, '127.0.0.1');
