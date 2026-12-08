import { spawn } from 'node:child_process';
import { mkdir, writeFile } from 'node:fs/promises';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { performance } from 'node:perf_hooks';

const __dirname = dirname(fileURLToPath(import.meta.url));
const chaptersDir = join(__dirname, 'chapters');
await mkdir(chaptersDir, { recursive: true });

const chapters = [
  { id: '1a-desk-without', start: 1, end: 9, mode: 'without', port: 5301 },
  { id: '1b-desk-with', start: 9, end: 18, mode: 'with', port: 5302 },
  { id: '2a-jar-without', start: 18, end: 27, mode: 'without', port: 5303 },
  { id: '2b-jar-with', start: 27, end: 36, mode: 'with', port: 5304 },
  { id: '3a-path-without', start: 36, end: 45, mode: 'without', port: 5305 },
  { id: '3b-path-with', start: 45, end: 54, mode: 'with', port: 5306 },
  { id: '4-scorecard', start: 54, end: 60, mode: 'with', port: 5307 },
];

function runNode(env) {
  return new Promise((resolve, reject) => {
    const p = spawn(process.execPath, ['pw-export-range.mjs'], {
      cwd: __dirname,
      env: { ...process.env, ...env },
      stdio: 'inherit',
    });
    p.on('exit', (c) => (c === 0 ? resolve() : reject(new Error('export ' + c))));
  });
}
function run(cmd, args) {
  return new Promise((resolve, reject) => {
    const p = spawn(cmd, args, { stdio: 'inherit' });
    p.on('exit', (c) => (c === 0 ? resolve() : reject(new Error(cmd + ' ' + c))));
  });
}

const timings = [];
for (const ch of chapters) {
  const raw = join(chaptersDir, `${ch.id}.mp4`);
  const finished = join(chaptersDir, `${ch.id}-finished.mp4`);
  console.log('\n###', ch.id);
  const t0 = performance.now();
  await runNode({
    START: String(ch.start),
    END: String(ch.end),
    MP4: raw,
    PORT: String(ch.port),
    FPS: '10',
    SCALE: '0.5',
  });
  const renderMs = Math.round(performance.now() - t0);
  const t1 = performance.now();
  if (ch.mode === 'with') {
    await run('ffmpeg', ['-y', '-i', raw, '-c', 'copy', finished]);
  } else {
    await run('ffmpeg', ['-y', '-i', raw, '-vf', 'scale=1280:720', '-c:v', 'libx264', '-preset', 'medium', '-crf', '20', finished]);
  }
  const finishMs = Math.round(performance.now() - t1);
  timings.push({ id: ch.id, mode: ch.mode, render_ms: renderMs, finish_ms: finishMs });
}

const list = join(chaptersDir, 'concat.txt');
const body = chapters
  .map((c) => `file '${join(chaptersDir, `${c.id}-finished.mp4`).replace(/\\/g, '/')}'`)
  .join('\n');
await writeFile(list, body);
await run('ffmpeg', ['-y', '-f', 'concat', '-safe', '0', '-i', list, '-c', 'copy', join(__dirname, 'ste100-with-vs-without.mp4')]);
await writeFile(join(chaptersDir, 'timings.json'), JSON.stringify(timings, null, 2));
console.log('DONE', timings);
