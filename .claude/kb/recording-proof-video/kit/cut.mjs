// Edits vscreen's raw screen recording into the proof video: starts at the first caption (the app's
// boot and the first screen's preparation are cut), ends at rec.stop(), and drops what rec.wait()
// marked as waiting beyond its first 1.5 s.
//   node cut.mjs <raw.mp4> <timeline.json> <video-start-epoch-ms file> <out.mp4>
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';

const [raw, timelinePath, startFile, out] = process.argv.slice(2);
if (!out) { console.error('Usage: cut.mjs <raw.mp4> <timeline.json> <video-start file> <out.mp4>'); process.exit(2); }
const tl = JSON.parse(fs.readFileSync(timelinePath, 'utf8'));
const t0 = Number(fs.readFileSync(startFile, 'utf8').trim());
const duration = Number(execFileSync('ffprobe', ['-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', raw], { encoding: 'utf8' }));
const sec = ms => (ms - t0) / 1000;

// ffmpeg's x11grab starts a moment after the wrapper notes t0: 0.3 s of margin before the caption.
const from = Math.max(0, sec(tl.firstCaption ?? tl.startedAt) - 0.3);
const to = Math.min(duration, sec(tl.stoppedAt ?? Date.now()) + 0.5);
const keep = [];
let cursor = from;
for (const [a, b] of [...(tl.cuts || [])].sort((x, y) => x[0] - y[0])) {
  const ca = sec(a), cb = sec(b);
  if (cb <= cursor || ca >= to) continue;
  if (ca > cursor) keep.push([cursor, ca]);
  cursor = Math.max(cursor, cb);
}
if (cursor < to) keep.push([cursor, to]);
const expr = keep.map(([a, b]) => `between(t,${a.toFixed(3)},${b.toFixed(3)})`).join('+');
console.log(`[proof] raw ${duration.toFixed(1)} s; keeping ${keep.map(([a, b]) => `${a.toFixed(1)}-${b.toFixed(1)}`).join(', ')}`);
// `select` leaves no frame rate on the stream, so x264 guessed a huge one and wrote H.264 level 6.2
// (8K): Safari, iOS and GitHub's mobile app refused to play PR #7's video. A fixed 30 fps and
// level 4.0 play everywhere at 1280x800.
execFileSync('ffmpeg', ['-y', '-loglevel', 'error', '-i', raw, '-vf', `select='${expr}',setpts=N/FRAME_RATE/TB`,
  '-an', '-r', '30', '-c:v', 'libx264', '-preset', 'medium', '-crf', '23', '-profile:v', 'high', '-level:v', '4.0',
  '-pix_fmt', 'yuv420p', '-movflags', '+faststart', out], { stdio: 'inherit' });
const final = Number(execFileSync('ffprobe', ['-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', out], { encoding: 'utf8' }));
console.log(`## Video\n${out}\n## Duration\n${final.toFixed(1)} s`);
