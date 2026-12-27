// Starting states that need more than a first run, for a scenario's before(ctx) hook (the app is
// not started yet). Proven on the rehearsal of 26/12/2026: the sequence in twoDevices() gives
// "Pull needed" on a save the other device changed and "Conflict" on one both changed.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const here = path.dirname(new URL(import.meta.url).pathname);
const pause = ms => new Promise(r => setTimeout(r, ms));

// Fake JKSV saves (random bytes): <dir>/<game>/main/{save.dat,meta.json}. Re-seeding a game
// rewrites it, so it changes its hash: that is how a scenario makes a local change.
export function seed(dir, kib, ...games) {
  execFileSync('bash', [path.join(here, '..', 'scripts', 'seed-jksv.sh'), dir, String(kib), ...games], { stdio: 'inherit' });
}

// A device already set up on the run's server, with one JKSV source: `waystone init` through the
// CLI, then the source written into its config.json. For 'main' (the GUI's device) the app then
// opens on the Unlock screen, not the library: no keychain on this VM, so unlockMain() on camera.
export function configure(ctx, device, { saves, name = 'Switch (JKSV)' }) {
  console.log(ctx.cli(device, ['init', '--server', ctx.davUrl, '--username', 'proof']));
  const home = device === 'main' ? path.join(ctx.run, 'home') : path.join(ctx.run, 'devices', device, 'home');
  const cfgPath = path.join(home, '.config', 'waystone', 'config.json');
  const cfg = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
  cfg.targets = [{ name, path: saves, adapter: 'jksv', system: 'switch' }];
  fs.writeFileSync(cfgPath, JSON.stringify(cfg, null, 2));
}

// main syncs `games`; device `other` writes then pushes its own copy of `theirs`; then main
// rewrites `mine` locally. Each write waits 1.5 s: a head's mtime is the save files' mtime, in
// whole seconds, and two copies written in the same second tie (the GUI then shows "In sync").
// A game in both `theirs` and `mine` becomes "Conflict", one only in `theirs` "Pull needed", one
// only in `mine` "Push needed".
export async function twoDevices(ctx, { games, theirs = [], mine = [], other = 'deck', kib = 64 }) {
  const mainSaves = path.join(ctx.saves, 'JKSV');
  seed(mainSaves, kib, ...games);
  configure(ctx, 'main', { saves: mainSaves });
  console.log(ctx.cli('main', ['sync']));
  if (theirs.length) {
    const otherSaves = path.join(ctx.run, 'devices', other, 'saves', 'JKSV');
    await pause(1500);
    seed(otherSaves, kib, ...theirs);
    console.log(ctx.cli(other, ['init', '--server', ctx.davUrl, '--username', 'proof']));
    console.log(ctx.cli(other, ['push', '--source', otherSaves, '--adapter', 'jksv', '--system', 'switch']));
  }
  if (mine.length) {
    await pause(1500);
    seed(mainSaves, kib, ...mine);
  }
}

// On camera: the Unlock screen of an unencrypted server asks for the WebDAV password again.
export async function unlockMain(rec) {
  await rec.waitFor({ label: 'WebDAV password' }, { timeout: 30000 });
  await rec.fill({ label: 'WebDAV password' }, 'proof');
  await rec.click({ css: 'button[type=submit]' });
}
