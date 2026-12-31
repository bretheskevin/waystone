// auto-detect-save-layout: Add source reads the folder and says what it found.
import fs from 'node:fs';

export async function before(ctx) {
  ctx.cli('main', ['init', '--server', ctx.davUrl, '--username', 'proof']);
  const p = `${ctx.run}/home/.config/waystone/config.json`;
  const cfg = JSON.parse(fs.readFileSync(p, 'utf8'));
  cfg.targets = [];
  fs.writeFileSync(p, JSON.stringify(cfg, null, 2));
}

export default async function scenario(rec, ctx) {
  const { FeatureMismatch } = ctx.kit;
  const S = ctx.saves;
  await ctx.devices.unlockMain(rec);
  await rec.waitFor({ text: 'Add a folder of saves to start syncing.' }, { timeout: 40000 });
  await rec.overlay();
  await ctx.kit.pause(500);
  const submit = { css: '[role=dialog] button[type=submit]' };
  const openDialog = async () => { await rec.click({ button: 'Add source' }); await rec.waitFor({ css: '[role=dialog]' }); };
  const typeFolder = async (p) => { await rec.type({ label: 'Folder' }, p, { delayMs: 15 }); };
  const mustSee = async (t) => rec.waitFor({ text: t }, { timeout: 10000 }).catch(() => { throw new FeatureMismatch(`hint "${t}" not shown`); });
  const gone = async (t) => { if (await rec.exists({ text: t })) throw new FeatureMismatch(`"${t}" should not be shown`); };

  // 1 · JKSV
  await rec.caption('1 · Switch saves', 'An empty library. Add source no longer asks for a save layout');
  await rec.scene('empty', { minMs: 3500 });
  await openDialog();
  await rec.type({ label: 'Name' }, 'Switch (JKSV)');
  await typeFolder(`${S}/jksv-saves`);
  await mustSee('JKSV saves for Switch');
  await gone('Save layout');
  if (await rec.exists({ label: 'System' })) throw new FeatureMismatch('System field shown for JKSV');
  await rec.caption('1 · Switch saves', 'Waystone read the folder: JKSV saves for Switch. No layout select, no System field', { place: 'top' });
  await rec.highlight({ text: 'JKSV saves for Switch' }, 'after');
  await rec.scene('jksv', { minMs: 5500 });
  await rec.clearHighlights();
  await rec.click(submit);
  await rec.waitFor({ text: 'Source added. Scanning its saves.' }, { timeout: 15000 }).catch(() => {});
  await rec.caption('1 · Switch saves', 'The source is added and its saves are scanned', { place: 'raised' });
  await rec.wait(() => ctx.kit.until(async () => (await ctx.kit.tiles(rec)).length === 3, 'three tiles', { timeout: 30000 }));
  await rec.scene('added', { minMs: 3500 });

  // 2 · mGBA
  await openDialog();
  await rec.type({ label: 'Name' }, 'mGBA saves');
  await typeFolder(`${S}/mgba-saves`);
  await mustSee('mGBA saves');
  await rec.waitFor({ label: 'System' });
  const sys = await rec.text({ css: '[role=dialog]' });
  for (const s of ['Game Boy Advance']) if (!sys.includes(s)) throw new FeatureMismatch(`System: ${s} missing`);
  await rec.caption('2 · Loose .sav files', 'Loose .sav files mean mGBA. The folder cannot say which console, so System appears with Game Boy Advance chosen', { place: 'top' });
  await rec.highlight({ label: 'System' }, 'after');
  await rec.scene('mgba', { minMs: 6000 });
  await rec.clearHighlights();
  await rec.caption('2 · Loose .sav files', 'The choices: Game Boy Advance, Game Boy Color or Game Boy', { place: 'top' });
  await rec.click({ css: '[role=dialog] [role=combobox]' });
  await rec.waitFor({ css: '[role=listbox]' });
  await ctx.kit.pause(500);
  const opts = await rec.text({ css: '[role=listbox]' });
  for (const o of ['Game Boy Advance', 'Game Boy Color', 'Game Boy']) if (!opts.includes(o)) throw new FeatureMismatch(`option ${o} missing`);
  await rec.scene('mgba-options', { minMs: 4000 });
  await rec.key('\uE00C');
  await rec.waitGone({ css: '[role=listbox]' });
  await rec.click({ button: 'Cancel' });
  await rec.waitGone({ css: '[role=dialog]' });

  // 3 · ROM folder
  await openDialog();
  await rec.type({ label: 'Name' }, 'GBA ROMs');
  await typeFolder(`${S}/gba-roms`);
  await mustSee('ROM folder, saves next to the ROMs');
  await rec.waitFor({ label: 'Emulator' });
  await rec.caption('3 · ROM folder', 'A ROM and its .sav side by side: a ROM folder. Emulator is offered, set to None because the saves sit next to the ROMs', { place: 'top' });
  await rec.highlight({ label: 'Emulator' }, 'after');
  await rec.scene('roms', { minMs: 6500 });
  await rec.clearHighlights();
  await rec.click({ button: 'Cancel' });
  await rec.waitGone({ css: '[role=dialog]' });

  // 4 · Empty folder
  await openDialog();
  await rec.type({ label: 'Name' }, 'New SD card');
  await typeFolder(`${S}/empty-folder`);
  await mustSee('No saves or ROMs found in this folder. Choose the folder that holds them.');
  await rec.caption('4 · Empty folder', 'An empty folder is refused: nothing to sync here, and Add source stays disabled', { place: 'top' });
  await rec.highlight({ text: 'No saves or ROMs found in this folder.' }, 'before');
  const dis = await rec.exec('return document.querySelector("[role=dialog] button[type=submit]").disabled');
  if (!dis) throw new FeatureMismatch('Add source enabled on an empty folder');
  await rec.scene('empty-folder', { minMs: 6000 });
  await rec.clearHighlights();
}
