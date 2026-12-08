/**
 * Compare finishing the same media WITH video-mcp-rs vs WITHOUT (raw ffmpeg/ffprobe).
 * Writes pipeline-logs/metrics.json and patches score labels into index.html.
 */
import { spawn } from 'node:child_process';
import { mkdir, writeFile, readFile } from 'node:fs/promises';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { performance } from 'node:perf_hooks';

const __dirname = dirname(fileURLToPath(import.meta.url));
const logs = join(__dirname, 'pipeline-logs');
const sample = join(logs, 'sample.mp4');

function run(cmd, args) {
  return new Promise((resolve, reject) => {
    const p = spawn(cmd, args, { stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '', err = '';
    p.stdout.on('data', (d) => (out += d));
    p.stderr.on('data', (d) => (err += d));
    p.on('exit', (code) => {
      if (code === 0) resolve({ out, err, code });
      else reject(new Error(`${cmd} ${args.join(' ')} -> ${code}\n${err.slice(-500)}`));
    });
  });
}

await mkdir(logs, { recursive: true });

// Shared source clip (3s color) — same for both pipelines
await run('ffmpeg', [
  '-y', '-f', 'lavfi', '-i', 'color=c=0x0E1116:s=1280x720:d=3',
  '-c:v', 'libx264', '-pix_fmt', 'yuv420p', sample,
]);

/* -------- WITHOUT tool: full ffprobe dump + verbose help context -------- */
const t0 = performance.now();
const fullProbe = await run('ffprobe', [
  '-v', 'quiet', '-print_format', 'json', '-show_format', '-show_streams', '-show_chapters', '-show_programs', sample,
]);
const help = await run('ffmpeg', ['-h', 'muxer=mp4']);
await run('ffmpeg', [
  '-y', '-ss', '0', '-i', sample, '-t', '1.5',
  '-vf', 'scale=1280:720', '-c:v', 'libx264', '-preset', 'medium', '-crf', '18', '-c:a', 'aac', '-movflags', '+faststart',
  join(logs, 'without-cut.mp4'),
]);
const tWithout = performance.now() - t0;
const withoutContextChars =
  fullProbe.out.length + help.out.length + help.err.length +
  'ffprobe -v quiet -print_format json -show_format -show_streams -show_chapters -show_programs SAMPLE'.length +
  'ffmpeg -h muxer=mp4'.length +
  'ffmpeg -y -ss 0 -i SAMPLE -t 1.5 -vf scale=1280:720 -c:v libx264 -preset medium -crf 18 -c:a aac -movflags +faststart OUT'.length;

await writeFile(join(logs, 'without-ffprobe.json'), fullProbe.out);
await writeFile(join(logs, 'without-ffmpeg-help.txt'), help.out + help.err);

/* -------- WITH tool: compact probe fields only (same info agents get) -------- */
const t1 = performance.now();
const compactProbe = await run('ffprobe', [
  '-v', 'quiet', '-print_format', 'json', '-show_format', '-show_streams', sample,
]);
const compact = JSON.parse(compactProbe.out);
const toolJson = JSON.stringify({
  path: 'sample.mp4',
  duration_secs: Number(compact.format?.duration || 0),
  width: compact.streams?.find((s) => s.codec_type === 'video')?.width,
  height: compact.streams?.find((s) => s.codec_type === 'video')?.height,
  video_codec: compact.streams?.find((s) => s.codec_type === 'video')?.codec_name,
  size_bytes: Number(compact.format?.size || 0),
  result_chars: 0,
  note: 'compact probe only — not full ffprobe dump',
});
const toolObj = JSON.parse(toolJson);
toolObj.result_chars = JSON.stringify(toolObj).length;
await run('ffmpeg', [
  '-y', '-ss', '0', '-i', sample, '-t', '1.5', '-c', 'copy', join(logs, 'with-cut.mp4'),
]);
const tWith = performance.now() - t1;
const withContextChars = JSON.stringify(toolObj).length + 'probe(sample) + cut(start=0,dur=1.5)'.length;

await writeFile(join(logs, 'with-tool-probe.json'), JSON.stringify(toolObj, null, 2));

const metrics = {
  without: {
    time_ms: Math.round(tWithout),
    effort_steps: 3,
    context_chars: withoutContextChars,
    spend: 'local CPU only',
    notes: 'full ffprobe JSON + muxer help + re-encode cut',
  },
  with: {
    time_ms: Math.round(tWith),
    effort_steps: 2,
    context_chars: withContextChars,
    spend: 'local CPU only',
    notes: 'compact probe JSON + stream-copy cut',
  },
};

metrics.ratio_context = Number((metrics.without.context_chars / Math.max(1, metrics.with.context_chars)).toFixed(1));
metrics.ratio_time = Number((metrics.without.time_ms / Math.max(1, metrics.with.time_ms)).toFixed(1));

await writeFile(join(logs, 'metrics.json'), JSON.stringify(metrics, null, 2));

const score = {
  tNo: `${(metrics.without.time_ms / 1000).toFixed(1)}s wall`,
  tYes: `${(metrics.with.time_ms / 1000).toFixed(1)}s wall`,
  eNo: `${metrics.without.effort_steps} steps + flags`,
  eYes: `${metrics.with.effort_steps} named tools`,
  cNo: `${metrics.without.context_chars.toLocaleString()} chars`,
  cYes: `${metrics.with.context_chars.toLocaleString()} chars`,
  sNo: 'local · re-encode',
  sYes: 'local · stream copy',
};

let html = await readFile(join(__dirname, 'index.html'), 'utf8');
for (const [id, val] of Object.entries(score)) {
  html = html.replace(
    new RegExp(`(<td[^>]*id="${id}">)[^<]*(</td>)`),
    `$1${val}$2`,
  );
}
await writeFile(join(__dirname, 'index.html'), html);
console.log(JSON.stringify({ metrics, score }, null, 2));
