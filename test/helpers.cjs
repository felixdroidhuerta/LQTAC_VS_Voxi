'use strict';
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

function tempDir(prefix = 'vsvoxi-') { return fs.mkdtempSync(path.join(os.tmpdir(), prefix)); }

// Motor Python para las pruebas de integración: LQTAC_VS con un venv local (ver test/README.md).
function engineRoot() {
  const candidates = [process.env.VS_VOXI_TEST_ENGINE, '/tmp/engine', path.resolve(__dirname, '..', '..', 'LQTAC_VS')].filter(Boolean);
  return candidates.find(candidate => fs.existsSync(path.join(candidate, 'app')) && (fs.existsSync(path.join(candidate, 'runtime', '.venv', 'bin', 'python3')) || fs.existsSync(path.join(candidate, 'runtime', '.venv', 'Scripts', 'python.exe')))) || null;
}

module.exports = { tempDir, engineRoot };
