/** Cut six 9s chapters from the 60s reel — with-tool (copy) vs without (re-encode) for half. */
import { spawn } from 'node:child_process';
import { mkdir } from 'node:fs/promises';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { performance } from 'node:perf_hooks';
import { writeFile } from 'node:fs/promises';

const __dirname = dirname(fileURLToPath(import.meta.url));
const src = join(__dirname, 'ste100-with-vs-without.mp4');
const outDir = join(__dirname, 'chapters');

const chapters = [
  { id: '1a-desk-without', start: 0, dur: 9, mode: 'without' },
  { id: '1b-desk-with', start: 9, dur: 9, mode: 'with' },
  { id: '2a-jar-without', start: 18, dur: 9, mode: 'without' },
  { id: '2b-jar-with', start: 27, dur: 9, mode: 'with' },
  { id: '3a-path-without', start: 36, dur: 9, mode: 'without' },
  { id: '3b-path-with', start: 45, dur: 9, mode: 'with' },
];

function run(cmd, args) {
  return new Promise((resolve, reject) => {
    const p = spawn(cmd, args, { stdio: 'inherit' });
    p.on('exit', (c) => (c === 0 ? resolve() : reject(new Error(String(c)))));
  });
}

await mkdir(outDir, { recursive: true });
const log = [];
for (const ch of chapters) {
  const out = join(outDir, `${ch.id}.mp4`);
  const t0 = performance.now();
  if (ch.mode === 'with') {
    await run('ffmpeg', ['-y', '-ss', String(ch.start), '-i', src, '-t', String(ch.dur), '-c', 'copy', out]);
  } else {
    await run('ffmpeg', [
      '-y', '-ss', String(ch.start), '-i', src, '-t', String(ch.dur),
      '-vf', 'scale=1280:720', '-c:v', 'libx264', '-preset', 'medium', '-crf', '20', out,
    ]);
  }
  const ms = Math.round(performance.now() - t0);
  log.push({ ...ch, ms, out });
  console.log(ch.id, ch.mode, `${ms}ms`);
}
await writeFile(join(outDir, 'cut-log.json'), JSON.stringify(log, null, 2));
console.log('chapters ready', outDir);
