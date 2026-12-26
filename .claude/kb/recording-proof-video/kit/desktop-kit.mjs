// Recording kit for the Waystone Tauri app: drives the real app through tauri-driver (W3C WebDriver,
// plain fetch, no dependency) and draws the proof overlay (caption, badge, highlight, pointer) inside
// its webview. The video itself is vscreen's x11grab of the whole virtual screen (scripts/record.sh);
// this kit only notes the times (first caption, cuts) that scripts/cut.mjs turns into the final edit.
// Same look as the skill's proof-kit.js: dark caption bar, rounded frames, one accent, system font.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const ELEMENT = 'element-6066-11e4-a52e-4f735466cecf';
const FONT = '-apple-system,BlinkMacSystemFont,"SF Pro Text","Helvetica Neue",Helvetica,Arial,sans-serif';
const TONES = { before: '#ff453a', after: '#30d158', neutral: '#0a84ff' };
const CALIBRATE = process.env.PROOF_CALIBRATE === '1';
// The part of a rec.wait() the video keeps before jumping to its end.
const WAIT_KEEP_MS = 1500;

export const pause = ms => new Promise(r => setTimeout(r, ms));

export class FeatureMismatch extends Error {
  constructor(msg) { super(`FEATURE_MISMATCH: ${msg}`); }
}
export class NoResult extends Error {
  constructor(msg) { super(`NO_RESULT: ${msg}`); }
}

async function wd(base, method, route, body) {
  const res = await fetch(`${base}${route}`, {
    method,
    headers: { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const json = await res.json().catch(() => ({}));
  if (!res.ok) {
    const v = json.value || {};
    throw new Error(`webdriver ${method} ${route}: ${res.status} ${v.error || ''} ${v.message || ''}`.trim());
  }
  return json.value;
}

// Finds elements in the page from a spec, so scenarios name what a viewer sees, not CSS:
//   'css selector' | { css } | { button: 'Sync all' } (button, tab, menu item or option by its
//   text or aria-label) | { label: 'Server URL' } (the control a <label> names) | { text: 'Done' }
//   (the smallest visible element containing that text) | { tile: 'Celeste' } (a library tile).
// Only visible elements count. Runs in the page; returns an array of elements.
const FIND = `
const spec = arguments[0];
const visible = el => { const r = el.getBoundingClientRect(); const s = getComputedStyle(el);
  return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && s.display !== 'none'; };
const norm = s => (s || '').replace(/\\s+/g, ' ').trim();
const isOverlay = el => !!el.closest('#proof-overlay');
let out = [];
if (typeof spec === 'string' || spec.css) {
  out = [...document.querySelectorAll(typeof spec === 'string' ? spec : spec.css)];
} else if (spec.button) {
  out = [...document.querySelectorAll('button,[role=button],[role=tab],[role=menuitem],[role=option],a')]
    .filter(el => norm(el.textContent) === spec.button || el.getAttribute('aria-label') === spec.button);
} else if (spec.label) {
  for (const l of document.querySelectorAll('label')) {
    if (norm(l.textContent) !== spec.label) continue;
    const c = l.htmlFor ? document.getElementById(l.htmlFor) : l.querySelector('input,select,textarea,button');
    if (c) out.push(c);
  }
  out.push(...document.querySelectorAll('[aria-label="' + spec.label.replace(/"/g, '\\\\"') + '"]'));
} else if (spec.tile) {
  out = [...document.querySelectorAll('[data-tile]')].filter(el => norm(el.querySelector(':scope > span')?.textContent) === spec.tile);
} else if (spec.text) {
  const all = [...document.querySelectorAll('body *')].filter(el => !isOverlay(el) && norm(el.innerText).includes(spec.text));
  out = all.filter(el => ![...el.children].some(c => all.includes(c)));
}
return out.filter(el => !isOverlay(el) && visible(el));
`;

const OVERLAY = `
const [font] = arguments;
if (document.getElementById('proof-overlay')) return;
const root = document.createElement('div');
root.id = 'proof-overlay';
Object.assign(root.style, { position: 'fixed', inset: '0', pointerEvents: 'none', zIndex: 2147483647 });
document.body.appendChild(root);
const dot = document.createElement('div');
dot.id = 'proof-pointer';
Object.assign(dot.style, {
  position: 'fixed', width: '18px', height: '18px', borderRadius: '50%', background: 'rgba(10,132,255,.28)',
  border: '2px solid #0a84ff', left: '-50px', top: '-50px', transform: 'translate(-50%,-50%)',
  transition: 'left .45s ease, top .45s ease, transform .12s ease',
});
root.appendChild(dot);
`;

export async function connect({ app, port, out = process.env.PROOF_OUT || '.', badge = '', badgePlace = 'bottom-left' } = {}) {
  const base = `http://127.0.0.1:${port}`;
  const caps = { capabilities: { alwaysMatch: { 'tauri:options': { application: app } } } };
  const session = await wd(base, 'POST', '/session', caps);
  const sid = session.sessionId;
  const s = (method, route, body) => wd(base, method, `/session/${sid}${route}`, body);
  const timeline = { startedAt: Date.now(), marks: [], cuts: [], scenes: [] };
  let lastVisible = Date.now();
  let hidden = 0; // ms spent inside rec.wait / prepare, cut from the video, since the last scene
  let shot = 0;
  fs.mkdirSync(out, { recursive: true });

  const exec = (script, ...args) => s('POST', '/execute/sync', { script, args });
  const refs = list => (list || []).map(e => ({ [ELEMENT]: e[ELEMENT] }));
  const all = async spec => refs(await exec(FIND, spec));

  const rec = {
    calibrating: CALIBRATE,
    timeline,
    exec,
    all,
    async find(spec, { timeout = 15000 } = {}) {
      const end = Date.now() + timeout;
      for (;;) {
        const found = await all(spec).catch(() => []);
        if (found.length) return found[0];
        if (Date.now() > end) throw new NoResult(`nothing matches ${JSON.stringify(spec)} after ${timeout} ms`);
        await pause(200);
      }
    },
    async exists(spec) { return (await all(spec)).length > 0; },
    async waitFor(spec, { timeout = 15000 } = {}) { return rec.find(spec, { timeout }); },
    async waitGone(spec, { timeout = 15000 } = {}) {
      const end = Date.now() + timeout;
      while ((await all(spec)).length) {
        if (Date.now() > end) throw new NoResult(`${JSON.stringify(spec)} still shown after ${timeout} ms`);
        await pause(200);
      }
    },
    async text(spec) { return exec('return arguments[0].innerText', await rec.find(spec)); },
    // x11grab films the real X cursor, idle at the screen's centre (WebDriver clicks never move it):
    // park it in the bottom-right corner; the drawn pointer shows the clicks.
    async overlay() {
      try { execFileSync('xdotool', ['mousemove', '1279', '799']); } catch (e) { console.log(`CURSOR_PARK_FAILED ${e.message}`); }
      await exec(OVERLAY, FONT);
      await rec.badge(badge);
    },

    // Moves the drawn pointer onto the element, then clicks it for real (WebDriver element click).
    async click(spec, { moveMs = 500 } = {}) {
      const el = typeof spec === 'object' && spec[ELEMENT] ? spec : await rec.find(spec);
      await exec(`const r = arguments[0].getBoundingClientRect(); arguments[0].scrollIntoView({ block: 'nearest' });
        const d = document.getElementById('proof-pointer'); if (!d) return;
        d.style.left = (r.left + r.width / 2) + 'px'; d.style.top = (r.top + r.height / 2) + 'px';`, el);
      if (!CALIBRATE) await pause(moveMs);
      await exec(`const d = document.getElementById('proof-pointer'); if (d) d.style.transform = 'translate(-50%,-50%) scale(.7)';`);
      await s('POST', `/element/${el[ELEMENT]}/click`, {});
      await exec(`const d = document.getElementById('proof-pointer'); if (d) setTimeout(() => d.style.transform = 'translate(-50%,-50%)', 150);`);
    },
    // Types on camera, one key at a time. For a secret use fill(), which sends it in one go and is
    // only for password fields (masked on screen).
    async type(spec, text, { delayMs = 55, clear = true } = {}) {
      const el = await rec.find(spec);
      await rec.click(el);
      if (clear) await s('POST', `/element/${el[ELEMENT]}/clear`, {});
      for (const ch of text) {
        await s('POST', `/element/${el[ELEMENT]}/value`, { text: ch });
        if (!CALIBRATE) await pause(delayMs);
      }
    },
    async fill(spec, text) {
      const el = await rec.find(spec);
      await rec.click(el);
      await s('POST', `/element/${el[ELEMENT]}/clear`, {});
      await s('POST', `/element/${el[ELEMENT]}/value`, { text });
    },
    async key(key) {
      // W3C key codes: Enter \uE007, Escape \uE00C, Tab \uE004.
      await s('POST', '/actions', { actions: [{ type: 'key', id: 'kb', actions: [{ type: 'keyDown', value: key }, { type: 'keyUp', value: key }] }] });
      await s('DELETE', '/actions');
    },

    async caption(step, text, { place = 'bottom' } = {}) {
      if (!timeline.firstCaption) timeline.firstCaption = Date.now();
      timeline.marks.push({ t: Date.now(), kind: 'caption', step, text });
      console.log(`CAPTION ${Date.now()} ${step} · ${text}`);
      await exec(`const [s, t, font, place] = arguments;
        document.getElementById('proof-caption')?.remove();
        const el = document.createElement('div'); el.id = 'proof-caption';
        const label = document.createElement('span'); label.textContent = s;
        Object.assign(label.style, { color: '#2997ff', fontWeight: '600', marginRight: '14px' });
        el.append(label, t);
        Object.assign(el.style, {
          position: 'fixed', left: '0', right: '0', margin: '0 auto', width: 'fit-content', maxWidth: '1100px',
          background: '#1d1d1f', color: '#f5f5f7', padding: '13px 24px', borderRadius: '14px', textWrap: 'balance',
          font: '500 19px/1.35 ' + font, letterSpacing: '-.01em', textAlign: 'left',
          border: '1px solid #3a3a3c', opacity: '0', transition: 'opacity .3s ease',
        }, { top: { top: '18px' }, raised: { bottom: '96px' } }[place] || { bottom: '28px' });
        (document.getElementById('proof-overlay') || document.body).appendChild(el);
        requestAnimationFrame(() => { el.style.opacity = '1'; });`, step, text, FONT, place);
    },
    async clearCaption() { await exec(`document.getElementById('proof-caption')?.remove()`); },
    async badge(text, place = badgePlace) {
      if (!text) return;
      await exec(`const [t, font, place] = arguments;
        let tag = document.getElementById('proof-badge');
        if (!tag) { tag = document.createElement('div'); tag.id = 'proof-badge';
          (document.getElementById('proof-overlay') || document.body).appendChild(tag); }
        tag.textContent = t;
        Object.assign(tag.style, { position: 'fixed', background: '#1d1d1f', color: '#a1a1a6', padding: '5px 10px',
          borderRadius: '8px', font: '500 12px/1.3 ' + font, border: '1px solid #3a3a3c',
          left: 'auto', right: 'auto', top: 'auto', bottom: 'auto' },
          { 'bottom-left': { left: '14px', bottom: '64px' }, 'top-right': { right: '14px', top: '14px' },
            'bottom-right': { right: '14px', bottom: '14px' } }[place]);`, text, FONT, place);
    },
    // Frames every element the spec matches; returns how many, for the step's assertion.
    async highlight(spec, tone = 'before') {
      const color = TONES[tone] || tone;
      const els = await all(spec);
      for (const el of els) {
        await exec(`const [el, c] = arguments; const r = el.getBoundingClientRect();
          const box = document.createElement('div'); box.className = 'proof-highlight';
          Object.assign(box.style, { position: 'fixed', left: (r.left - 6) + 'px', top: (r.top - 6) + 'px',
            width: (r.width + 12) + 'px', height: (r.height + 12) + 'px', border: '2px solid ' + c, borderRadius: '10px',
            background: c + '12', boxSizing: 'border-box', opacity: '0', transition: 'opacity .3s ease' });
          (document.getElementById('proof-overlay') || document.body).appendChild(box);
          requestAnimationFrame(() => { box.style.opacity = '1'; });`, el, color);
      }
      return els.length;
    },
    async clearHighlights() { await exec(`document.querySelectorAll('.proof-highlight').forEach(e => e.remove())`); },

    // A scene is on screen: hold it minMs so its caption can be read (no narration in this project).
    // Calibration: a screenshot of the whole virtual screen instead of the wait.
    async scene(id, { minMs = 4000 } = {}) {
      const now = Date.now();
      timeline.scenes.push({ id, t: now, minMs, visibleBefore: Math.round((now - lastVisible - hidden) / 100) / 10 });
      timeline.marks.push({ t: now, kind: 'scene', id });
      if (CALIBRATE) {
        await pause(600); // let the caption, frames and pointer finish their transitions
        const file = path.join(out, 'calib', `${String(++shot).padStart(2, '0')}-${id}.png`);
        fs.mkdirSync(path.dirname(file), { recursive: true });
        try { execFileSync('import', ['-window', 'root', file]); } catch (e) { console.log(`CALIB_SHOT_FAILED ${e.message}`); }
        console.log(`CALIB ${file}`);
      } else {
        await pause(minMs);
      }
      lastVisible = Date.now();
      hidden = 0;
    },
    // Waits on the app (a sync, a scan): the video keeps the first 1.5 s, then jumps to the result.
    async wait(fn) {
      const t0 = Date.now();
      try { return await fn(); } finally {
        const t1 = Date.now();
        if (t1 - t0 > WAIT_KEEP_MS + 300) {
          timeline.cuts.push([t0 + WAIT_KEEP_MS, t1]);
          hidden += t1 - t0 - WAIT_KEEP_MS;
        }
      }
    },
    async screenshot(file) {
      fs.mkdirSync(path.dirname(file), { recursive: true });
      execFileSync('import', ['-window', 'root', file]);
      return file;
    },
    async stop() {
      timeline.stoppedAt = Date.now();
      fs.writeFileSync(path.join(out, 'timeline.json'), JSON.stringify(timeline, null, 2));
      if (CALIBRATE) fs.writeFileSync(path.join(out, 'calib', 'steps.json'), JSON.stringify(timeline.scenes, null, 2));
      await wd(base, 'DELETE', `/session/${sid}`).catch(e => console.log(`SESSION_CLOSE_FAILED ${e.message}`));
      return path.join(out, 'timeline.json');
    },
  };
  return rec;
}

// Library tiles as the grid shows them: [{ name, status }], for the step assertions.
export async function tiles(rec) {
  return rec.exec(`return [...document.querySelectorAll('[data-tile]')].map(t => {
    const s = t.querySelectorAll(':scope > span'); return { name: s[0]?.textContent.trim(), status: s[1]?.textContent.trim() }; })`);
}

// Polls until check() returns a truthy value, else throws NO_RESULT.
export async function until(check, what, { timeout = 30000, everyMs = 300 } = {}) {
  const end = Date.now() + timeout;
  for (;;) {
    const v = await check().catch(() => null);
    if (v) return v;
    if (Date.now() > end) throw new NoResult(`${what} after ${timeout} ms`);
    await pause(everyMs);
  }
}
