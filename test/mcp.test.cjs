'use strict';
// Servidor MCP real contra el motor Python real (LQTAC_VS con un venv). Se salta si no hay motor.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { McpStdioClient } = require('../mcp/client.cjs');
const { tempDir, engineRoot } = require('./helpers.cjs');

const ENGINE = engineRoot();
const ffmpeg = ENGINE && ['tools/ffmpeg/bin/ffmpeg.exe', 'tools/ffmpeg/ffmpeg.exe'].map(p => path.join(ENGINE, p)).find(p => fs.existsSync(p));

test('el servidor MCP lista y ejecuta las herramientas de Voice Studio', { skip: !ENGINE || !ffmpeg ? 'sin motor Python de pruebas' : false, timeout: 60000 }, async () => {
  const data = tempDir('mcpdata-');
  const tone = path.join(data, 'tono.wav');
  execFileSync(ffmpeg, ['-hide_banner', '-loglevel', 'error', '-f', 'lavfi', '-i', 'sine=frequency=440:duration=3', '-ar', '22050', tone]);
  const client = new McpStdioClient('vs-voxi', { command: process.execPath, args: [path.join(__dirname, '..', 'mcp', 'server.cjs')], env: { LQTAC_VOICE_SOURCE_ROOT: ENGINE, LQTAC_VOICE_DATA_ROOT: data } });
  try {
    await client.connect();
    assert.equal(client.info.serverInfo.name, 'voice-studio-mcp');
    const tools = await client.listTools();
    assert.equal(tools.length, 18);
    assert.ok(tools.every(tool => tool.annotations && typeof tool.annotations.readOnlyHint === 'boolean'));

    // Varias peticiones a la vez: el motor Python las atiende en paralelo.
    const started = Date.now();
    const analyses = await Promise.all([1, 2, 3, 4].map(() => client.callTool('voice_analyze_audio', { path: tone })));
    for (const analysis of analyses) { assert.ok(Math.abs(analysis.duration - 3) < 0.05); assert.ok(analysis.peaks.length >= 80); assert.ok(Math.max(...analysis.peaks) > 0.1); }
    assert.ok(Date.now() - started < 15000);

    const converted = await client.callTool('voice_convert_audio', { input_path: tone, profile: 'wav_16k', name: 'tono16k' });
    assert.ok(fs.existsSync(converted.path));
    const split = await client.callTool('voice_split_audio', { input_path: tone, split_points: [1, 2] });
    assert.equal(split.files.length, 3);
    const merged = await client.callTool('voice_merge_audio', { input_paths: split.files.map(file => file.path), mode: 'append' });
    assert.ok(fs.existsSync(merged.path));
    const edited = await client.callTool('voice_render_audio', { input_path: tone, cuts: [[0, 1]], effect: 'radio' });
    assert.ok(fs.existsSync(edited.path));

    const projects = await client.callTool('voice_project_list', {});
    assert.deepEqual(projects.projects, []);
    await assert.rejects(client.callTool('voice_project_read', { project: '../../fuera' }), /carpeta local de proyectos|no encontrado/i);
    await assert.rejects(client.callTool('no_existe', {}), /desconocida/);
  } finally { client.close(); }
});
