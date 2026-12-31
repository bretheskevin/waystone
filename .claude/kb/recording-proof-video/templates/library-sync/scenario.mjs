// library-sync: the GUI's core flow on a fresh PC. First-run setup against the run's WebDAV server
// (unencrypted), a JKSV source added by typing its folder, the library grid with "Push needed",
// Sync all with the progress strip and the result toast, then every tile "In sync".
// Run: scripts/record.sh <worktree> templates/library-sync/scenario.mjs <out-dir> "<badge>"
// Labels are copied from app/ui/src (SetupWizard.tsx, LibraryScreen.tsx, SourceFormDialog.tsx,
// SyncStrip.tsx, lib/status.ts) and sync/src/engine.rs (the toast's headline).

const GAMES = ['Celeste', 'Hades', 'Hollow Knight', 'Stardew Valley', 'Super Mario Odyssey'];

export default async function scenario(rec, ctx) {
  const { FeatureMismatch, tiles, until } = ctx.kit;
  const folder = `${ctx.saves}/JKSV`;

  // 1 · Setup, step 1: the server
  await rec.waitFor({ text: 'Connect your server' }, { timeout: 30000 });
  await rec.overlay();
  await rec.caption('1 · First run', 'A new PC: Waystone asks for the WebDAV server that keeps the saves');
  await rec.scene('setup-empty', { minMs: 3500 });
  await rec.type({ label: 'Server URL' }, ctx.davUrl, { delayMs: 35 });
  await rec.caption('1 · First run', 'The URL has a path. Username and password are optional: this server needs no sign-in');
  await rec.highlight({ text: 'Leave it empty if your server needs no sign-in.' }, 'neutral');
  await rec.scene('setup-filled', { minMs: 4500 });
  await rec.clearHighlights();
  await rec.click({ button: 'Continue' });

  // Step 2: encryption, left off
  await rec.waitFor({ text: 'Step 2 of 3' });
  await rec.caption('1 · First run', 'Encryption stays off for this demo server');
  await rec.scene('setup-encryption', { minMs: 3500 });
  await rec.click({ button: 'Set up' });
  await rec.wait(() => rec.waitFor({ text: "You're connected" }, { timeout: 30000 }));
  const joined = await rec.text({ text: 'Server set up without encryption.' }).catch(() => null);
  if (!joined) throw new FeatureMismatch('setup result: "Server set up without encryption." not shown');
  await rec.caption('1 · First run', 'The empty server is now set up for this PC');
  await rec.scene('setup-done', { minMs: 3500 });
  await rec.click({ button: 'Continue' });

  // 2 · Add a source: the folder is typed (the native picker behind Browse can't be driven here)
  await rec.waitFor({ text: 'Add a folder of saves to start syncing.' }, { timeout: 20000 });
  await rec.caption('2 · Add a source', 'An empty library: no folder of saves yet');
  await rec.scene('library-empty', { minMs: 3000 });
  await rec.click({ button: 'Add source' });
  await rec.waitFor({ css: '[role=dialog]' });
  await rec.caption('2 · Add a source', 'The folder where JKSV dumps the Switch saves, typed in');
  await rec.type({ label: 'Name' }, 'Switch (JKSV)');
  await rec.type({ label: 'Folder' }, folder, { delayMs: 20 });
  // The layout is read from the folder once typing stops: the hint under Folder names it.
  await rec.waitFor({ text: 'JKSV saves for Switch' }, { timeout: 10000 })
    .catch(() => { throw new FeatureMismatch('no "JKSV saves for Switch" hint under the folder'); });
  await rec.highlight({ text: 'JKSV saves for Switch' }, 'neutral');
  await rec.scene('source-form', { minMs: 3500 });
  await rec.clearHighlights();
  await rec.click({ css: '[role=dialog] button[type=submit]' });

  // 3 · Before: the grid, every save "Push needed"
  await rec.wait(() => until(async () => {
    const t = await tiles(rec);
    return t.length === GAMES.length && t.every(x => x.status !== 'Checking' && x.status !== 'Not checked') && t;
  }, 'the five tiles scanned', { timeout: 30000 }));
  const before = await tiles(rec);
  const names = before.map(t => t.name).sort();
  if (JSON.stringify(names) !== JSON.stringify(GAMES)) throw new FeatureMismatch(`tiles ${names.join(', ')}`);
  if (!before.every(t => t.status === 'Push needed')) throw new FeatureMismatch(`statuses before sync: ${before.map(t => t.status).join(', ')}`);
  await rec.caption('3 · Before', 'Five Switch saves found, none on the server yet: Push needed');
  await rec.highlight({ css: '[data-tile] > span:last-child' }, 'before');
  await rec.scene('library-before', { minMs: 4500 });
  await rec.clearHighlights();
  await rec.click({ tile: 'Hollow Knight' });
  await rec.waitFor({ text: 'Not on the server yet' });
  await rec.caption('3 · Before', 'Its detail panel: Server says "Not on the server yet"');
  await rec.highlight({ text: 'Not on the server yet' }, 'before');
  await rec.scene('detail-before', { minMs: 4500 });
  await rec.clearHighlights();

  // 4 · Sync all: the progress strip, then the result toast
  await rec.caption('4 · Sync all', 'One click uploads every save; the strip follows each one', { place: 'raised' });
  await rec.click({ button: 'Sync all' });
  await rec.waitFor({ css: 'main [role=status]' }, { timeout: 10000 });
  await until(() => rec.exists({ text: 'Syncing ' }), 'the strip naming a save', { timeout: 15000 }).catch(() => null);
  await rec.highlight({ css: 'main [role=status]' }, 'neutral');
  await rec.scene('sync-progress', { minMs: 2500 });
  await rec.clearHighlights();
  const toast = await rec.wait(() => rec.waitFor({ text: 'Done — ' }, { timeout: 90000 }));
  await ctx.kit.pause(700); // the toast slides in: frame it once it has landed
  const headline = await rec.exec('return arguments[0].innerText', toast);
  if (!/Done — 5 uploaded/.test(headline)) throw new FeatureMismatch(`toast "${headline}", expected "Done — 5 uploaded"`);
  await rec.caption('4 · Sync all', `Result: ${headline.trim()}`, { place: 'raised' });
  await rec.highlight({ text: 'Done — ' }, 'after');
  await rec.scene('sync-result', { minMs: 3500 });
  await rec.clearHighlights();

  // 5 · After: every tile "In sync", and the detail panel says so
  await rec.wait(() => until(async () => {
    const t = await tiles(rec);
    return t.length === GAMES.length && t.every(x => x.status === 'In sync') && t;
  }, 'every tile In sync', { timeout: 30000 }));
  await rec.caption('5 · After', 'Every save is now In sync with the server');
  await rec.highlight({ css: '[data-tile] > span:last-child' }, 'after');
  await rec.scene('library-after', { minMs: 4000 });
  await rec.clearHighlights();
  await rec.waitFor({ text: 'This PC and the server have the same save.' });
  const panel = await rec.text({ css: 'aside[aria-label="Selected game"]' });
  if (/Not on the server yet/.test(panel) || !/from this PC/.test(panel)) throw new FeatureMismatch(`detail panel after sync: ${panel.replace(/\s+/g, ' ')}`);
  await rec.caption('5 · After', 'Server now shows a time, from this PC');
  await rec.highlight({ text: 'from this PC' }, 'after');
  await rec.scene('detail-after', { minMs: 5000 });
}
