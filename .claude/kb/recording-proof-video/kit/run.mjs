// Runs one scenario inside the virtual screen (scripts/record.sh starts it under vscreen):
// tauri-driver up, the scenario's before() hook (CLI devices, extra seed), the app started through a
// WebDriver session, the scenario, then everything stopped. Exit codes: 0 ok, 3 FEATURE_MISMATCH,
// 4 NO_RESULT, 1 anything else.
//   node run.mjs <scenario.mjs>
// Environment (set by record.sh): PROOF_APP, PROOF_RUN, PROOF_OUT, PROOF_DAV_URL, PROOF_BADGE,
// PROOF_DRIVER_PORT, PROOF_NATIVE_PORT, PROOF_CALIBRATE.
import { spawn, execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import * as kit from './desktop-kit.mjs';
import * as devices from './devices.mjs';

const { connect, pause } = kit;

const here = path.dirname(new URL(import.meta.url).pathname);
const scenarioPath = path.resolve(process.argv[2] || '');
const env = name => process.env[name] || (() => { throw new Error(`${name} is not set (run through scripts/record.sh)`); })();

const run = env('PROOF_RUN');
const out = env('PROOF_OUT');
const app = env('PROOF_APP');
const port = Number(env('PROOF_DRIVER_PORT'));
const nativePort = Number(env('PROOF_NATIVE_PORT'));

// The CLI of one fake device: 'main' is the GUI's own config (same HOME), any other name gets its
// own HOME, so its own config.json and device id. Returns its stdout; throws when it exits non-zero.
function cli(device, args, { password = 'proof' } = {}) {
  return execFileSync('bash', [path.join(here, '..', 'scripts', 'device.sh'), run, device, ...args], {
    env: { ...process.env, WAYSTONE_WEBDAV_PASSWORD: password }, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'],
  });
}

async function waitDriver() {
  for (let i = 0; i < 100; i++) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/status`);
      if (res.ok) return;
    } catch { /* not up yet */ }
    await pause(100);
  }
  throw new Error(`tauri-driver did not answer on ${port}`);
}

let driver;
let code = 0;
try {
  const scenario = await import(pathToFileURL(scenarioPath).href);
  const ctx = { run, out, app, davUrl: env('PROOF_DAV_URL'), saves: path.join(run, 'saves'), cli, kit, devices, calibrating: process.env.PROOF_CALIBRATE === '1' };
  if (scenario.before) {
    console.log('[proof] before() hook');
    await scenario.before(ctx);
  }
  driver = spawn('tauri-driver', ['--port', String(port), '--native-port', String(nativePort), '--native-driver', '/usr/bin/WebKitWebDriver'], {
    stdio: ['ignore', fs.openSync(path.join(run, 'tauri-driver.log'), 'a'), fs.openSync(path.join(run, 'tauri-driver.log'), 'a')],
  });
  fs.writeFileSync(path.join(run, 'driver.pid'), String(driver.pid));
  await waitDriver();
  console.log(`[proof] tauri-driver up on ${port}; starting the app`);
  const rec = await connect({ app, port, out, badge: process.env.PROOF_BADGE || '' });
  ctx.rec = rec;
  await scenario.default(rec, ctx);
  console.log(`TIMELINE ${await rec.stop()}`);
} catch (e) {
  console.error('RECORD_FAILED', e);
  code = /FEATURE_MISMATCH/.test(e.message) ? 3 : /NO_RESULT/.test(e.message) ? 4 : 1;
  try { execFileSync('import', ['-window', 'root', path.join(out, 'failure.png')]); console.error(`FAILURE_SHOT ${path.join(out, 'failure.png')}`); } catch { /* no screen */ }
} finally {
  if (driver) {
    driver.kill('SIGTERM');
    await pause(500);
  }
}
process.exit(code);
