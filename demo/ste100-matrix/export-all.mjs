import { spawn } from 'node:child_process';
import { mkdir, writeFile } from 'node:fs/promises';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { performance } from 'node:perf_hooks';

const __dirname = dirname(fileURLToPath(import.meta.url));
const chaptersDir = join(__dirname, 'chapters');
await mkdir(chaptersDir, { recursive: true });

const chapters = [
  { id: '1a-desk-without', start: 0, end: 9, mode: 'without', port: 5201 },
  { id: '1b-desk-with', start: 9, end: 18, mode: 'with', port: 5202 },
  { id: '2a-jar-without', start: 18, end: 27, mode: 'without', port: 5203 },
  { id: '2b-jar-with', start: 27, end: 36, mode: 'with', port: 5204 },
  { id: '3a-path-without', start: 36, end: 45, mode: 'without', port: 5205 },
  { id: '3b-path-with', start: 45, end: 54, mode: 'with', port: 5206 },
  { id: '4-scorecard', start: 54, end: 60, mode: 'with', port: 5207 },
];

function run(cmd, args, env = {}) {
  return new Promise((resolve, reject) => {
    const p = spawn(cmd, args, { cwd: __dirname, env: { ...process.env, ...env }, stdio: 'inherit', shell: true });
    p.on('exit', (c) => (c === 0 ? resolve() : reject(new Error(`${cmd} exit ${c}`))));
  });
}

const timings = [];
for (const ch of chapters) {
  const mp4 = join(chaptersDir, `${ch.id}.mp4`);
  const t0 = performance.now();
  console.log('\n===', ch.id, ch.mode, '===');
  await run('node', ['export-range.mjs'], {
    START: String(ch.start),
    END: String(ch.end),
    MP4: mp4,
    PORT: String(ch.port),
    FPS: '12',
    SCALE: '0.5',
  });
  const renderMs = Math.round(performance.now() - t0);

  // Second pass: with-tool = stream copy identity; without = needless re-encode (simulates heavy path)
  const finished = join(chaptersDir, `${ch.id}-finished.mp4`);
  const t1 = performance.now();
  if (ch.mode === 'with') {
    await run('ffmpeg', ['-y', '-i', mp4, '-c', 'copy', finished]);
  } else {
    await run('ffmpeg', ['-y', '-i', mp4, '-vf', 'scale=1280:720', '-c:v', 'libx264', '-preset', 'medium', '-crf', '20', finished]);
  }
  const finishMs = Math.round(performance.now() - t1);
  timings.push({ id: ch.id, mode: ch.mode, render_ms: renderMs, finish_ms: finishMs });
}

// Concat all finished chapters into one 60s reel (with-tool concat demuxer)
const list = join(chaptersDir, 'concat.txt');
const body = chapters.map((c) => `file '${join(chaptersDir, `${c.id}-finished.mp4`).replace(/\\/g, '/')}'`).join('\n');
await writeFile(list, body);
await run('ffmpeg', ['-y', '-f', 'concat', '-safe', '0', '-i', list, '-c', 'copy', join(__dirname, 'ste100-with-vs-without.mp4')]);
await writeFile(join(chaptersDir, 'timings.json'), JSON.stringify(timings, null, 2));
console.log('ALL DONE', timings);
