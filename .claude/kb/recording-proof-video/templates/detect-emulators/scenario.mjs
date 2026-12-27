// detect-emulators: the desktop app finds emulators on the PC and recognizes one from its executable.
// Labels copied from app/ui/src/features/library (DetectedBanner, DetectedList, DetectedNote, EmulatorAppPicker, SourceForm).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';

export async function before(ctx) {
  ctx.cli('main', ['init', '--server', ctx.davUrl, '--username', 'proof']);
  const p = `${ctx.run}/home/.config/waystone/config.json`;
  const cfg = JSON.parse(fs.readFileSync(p, 'utf8'));
  cfg.targets = [];
  fs.writeFileSync(p, JSON.stringify(cfg, null, 2));
}

const reveal = async (rec, spec) => { const el = await rec.find(spec); await rec.exec('arguments[0].scrollIntoView({block:"center"})', el); await new Promise(r => setTimeout(r, 400)); };
const top = rec => rec.exec('document.querySelector("[role=dialog]").scrollTop = 0');

const ROW = 'section[aria-label="Found on this PC"] li button';

async function pickFile(ctx, rec, path) {
  await rec.click({ button: 'Choose emulator app…' });
  await ctx.kit.pause(2500);
  if (rec.calibrating) { await rec.screenshot(`${ctx.out}/calib/dialog-${Date.now()}.png`); }
  execFileSync('xdotool', ['key', 'ctrl+l']);
  await ctx.kit.pause(500);
  execFileSync('xdotool', ['type', '--delay', '60', path]);
  await ctx.kit.pause(800);
  execFileSync('xdotool', ['key', 'Return']);
  await ctx.kit.pause(500);
}

export default async function scenario(rec, ctx) {
  const { FeatureMismatch, until } = ctx.kit;
  const home = `${ctx.run}/home`;
  await ctx.devices.unlockMain(rec);
  await rec.waitFor({ text: 'emulators found on this PC' }, { timeout: 40000 });
  await rec.overlay();
  await ctx.kit.pause(500);

  // 1 · Banner
  await rec.caption('1 · On start', 'Waystone looked for emulators on this PC by itself, and only suggests them');
  await rec.highlight({ text: '2 emulators found on this PC' }, 'neutral');
  await rec.scene('banner', { minMs: 5500 });
  await rec.clearHighlights();
  await rec.click({ button: 'Review' });
  await rec.waitFor({ text: 'Found on this PC' });
  await rec.waitFor({ css: ROW });
  await ctx.kit.pause(600);

  // 2 · List
  const rows = await rec.all(ROW);
  if (rows.length !== 2) throw new FeatureMismatch(`found list has ${rows.length} rows, expected 2`);
  const listText = await rec.text({ css: 'section[aria-label="Found on this PC"]' });
  if (!/RetroArch/.test(listText) || !/mGBA/.test(listText) || !/1 save/.test(listText)) throw new FeatureMismatch(`list: ${listText.replace(/\s+/g, ' ')}`);
  await rec.caption('2 · Add source', 'RetroArch and mGBA, each with the save folder it was found in and a save count', { place: 'top' });
  await rec.highlight({ css: ROW }, 'after');
  await rec.scene('list', { minMs: 6500 });
  await rec.clearHighlights();

  // 3 · Pick RetroArch
  await rec.click({ css: ROW });
  await rec.waitFor({ text: 'Found RetroArch' });
  await ctx.kit.pause(600);
  await rec.caption('3 · Pick one', "The form is filled in from RetroArch's own settings. Nothing is added yet", { place: 'top' });
  await rec.highlight({ text: 'Found RetroArch' }, 'neutral');
  await rec.scene('retroarch-form', { minMs: 6500 });
  await rec.clearHighlights();
  await reveal(rec, { label: 'Emulator save folder' });
  await rec.caption('3 · Pick one', 'Save layout, emulator and its save folder are set too. The library behind is still empty', { place: 'top' });
  await rec.highlight({ label: 'Emulator save folder' }, 'neutral');
  await rec.scene('still-empty', { minMs: 6000 });
  await rec.clearHighlights();
  await rec.click({ css: '[role=dialog] button[type=submit]' });
  await rec.waitFor({ text: 'Source added. Scanning its saves.' }, { timeout: 15000 });
  await ctx.kit.pause(700);
  await rec.caption('3 · Pick one', 'Source added: its Golden Sun save is in the library', { place: 'raised' });
  await rec.wait(() => until(async () => (await ctx.kit.tiles(rec)).some(t => t.name === 'Golden Sun'), 'Golden Sun tile', { timeout: 30000 }));
  await rec.highlight({ tile: 'Golden Sun' }, 'after');
  await rec.scene('added', { minMs: 5000 });
  await rec.clearHighlights();
  const banner = await rec.text({ text: 'found on this PC' });
  if (!/^1 emulator found/.test(banner.trim())) throw new FeatureMismatch(`banner "${banner}", expected 1 emulator`);
  await rec.caption('3 · Pick one', 'The banner now counts one emulator left: mGBA', { place: 'raised' });
  await rec.highlight({ text: '1 emulator found on this PC' }, 'after');
  await rec.scene('banner-1', { minMs: 4500 });
  await rec.clearHighlights();

  // 4 · Executable as source
  await rec.click({ button: 'Add source' });
  await rec.waitFor({ button: 'Choose emulator app…' });
  await rec.caption('4 · Emulator app', 'Not in the list? Point to the emulator itself. Waystone never runs it', { place: 'top' });
  await rec.highlight({ text: 'Not listed? Point to the emulator itself.' }, 'neutral');
  await rec.scene('picker-hint', { minMs: 4500 });
  await rec.clearHighlights();
  await pickFile(ctx, rec, `${home}/Emu/melonDS/melonDS`);
  await rec.waitFor({ text: 'Found melonDS' }, { timeout: 15000 });
  await top(rec);
  await ctx.kit.pause(600);
  const note = await rec.text({ text: 'Found melonDS' });
  if (!/Portable install next to the app/.test(note)) throw new FeatureMismatch(`note "${note}"`);
  await rec.caption('4 · Emulator app', 'melonDS recognized from its name and the portable folder beside it. Folder and emulator are filled in', { place: 'top' });
  await rec.highlight({ text: 'Found melonDS' }, 'neutral');
  await rec.scene('melonds-form', { minMs: 7000 });
  await rec.clearHighlights();
  await reveal(rec, { label: 'Emulator save folder (optional, empty = next to the ROMs)' });
  await rec.caption('4 · Emulator app', 'The save folder is optional: empty means next to the ROMs', { place: 'top' });
  await rec.highlight({ label: 'Emulator save folder (optional, empty = next to the ROMs)' }, 'neutral');
  await rec.scene('melonds-optional', { minMs: 5000 });
  await rec.clearHighlights();

  // 5 · A file that is not an emulator
  await pickFile(ctx, rec, `${home}/notes.txt`);
  await rec.waitFor({ text: 'is not an emulator Waystone knows' }, { timeout: 15000 });
  await reveal(rec, { text: 'is not an emulator Waystone knows' });
  await ctx.kit.pause(500);
  await rec.caption('5 · Not an emulator', 'A random file is refused with a clear message', { place: 'top' });
  await rec.highlight({ text: 'is not an emulator Waystone knows' }, 'before');
  await rec.scene('rejected', { minMs: 6000 });
}
