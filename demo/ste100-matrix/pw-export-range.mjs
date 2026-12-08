import { createServer } from 'node:http';
import { readFile, mkdir, rm } from 'node:fs/promises';
import { extname, join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawn } from 'node:child_process';
import { chromium } from 'playwright-core';

const __dirname = dirname(fileURLToPath(import.meta.url));
const FPS = Number(process.env.FPS || 12);
const WIDTH = Number(process.env.WIDTH || 1080);
const HEIGHT = Number(process.env.HEIGHT || 1920);
const START = Number(process.env.START || 0);
const END = Number(process.env.END || 9);
const PORT = Number(process.env.PORT || 5220);
const MP4 = process.env.MP4 || join(__dirname, `clip-${START}-${END}.mp4`);
const OUT = process.env.OUT || join(__dirname, `pw-frames-${START}-${END}`);
const CHROME = (process.env.PUPPETEER_EXECUTABLE_PATH || 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe');

const mime = { '.html': 'text/html', '.js': 'text/javascript', '.jpg': 'image/jpeg', '.png': 'image/png' };
const server = createServer(async (req, res) => {
  let p = new URL(req.url, 'http://127.0.0.1').pathname;
  if (p === '/') p = '/index.html';
  try {
    const data = await readFile(join(__dirname, p));
    res.writeHead(200, { 'Content-Type': mime[extname(p)] || 'application/octet-stream', 'Cache-Control': 'no-store' });
    res.end(data);
  } catch { res.writeHead(404); res.end('x'); }
});
await new Promise((r) => server.listen(PORT, '127.0.0.1', r));

await rm(OUT, { recursive: true, force: true });
await mkdir(OUT, { recursive: true });
await mkdir(dirname(MP4), { recursive: true });

const browser = await chromium.launch({
  executablePath: CHROME,
  headless: true,
  args: ['--disable-dev-shm-usage'],
});
const page = await browser.newPage({ viewport: { width: WIDTH, height: HEIGHT } });
await page.goto(`http://127.0.0.1:${PORT}/index.html?clean=1`, { waitUntil: 'load', timeout: 60000 });
await page.waitForFunction(() => window.OPENER?.ready);
const total = Math.ceil((END - START) * FPS);
console.log(`pw ${WIDTH}x${HEIGHT} ${START}-${END}s ${total} frames @${FPS}fps`);
for (let i = 0; i < total; i++) {
  const t = START + i / FPS;
  await page.evaluate((time) => {
    window.OPENER.tl.pause();
    window.OPENER.tl.time(time);
  }, t);
  await page.screenshot({
    path: join(OUT, `f${String(i).padStart(5, '0')}.jpg`),
    type: 'jpeg',
    quality: 82,
    clip: { x: 0, y: 0, width: WIDTH, height: HEIGHT },
  });
  if (i % FPS === 0) console.log(`f ${i}/${total}`);
}
await browser.close();
server.close();
await new Promise((resolve, reject) => {
  const ff = spawn(
    'ffmpeg',
    [
      '-y', '-framerate', String(FPS), '-i', join(OUT, 'f%05d.jpg'),
      '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-crf', '18',
      '-vf', `scale=${WIDTH}:${HEIGHT}:flags=lanczos`,
      MP4,
    ],
    { stdio: 'inherit' },
  );
  ff.on('exit', (c) => (c === 0 ? resolve() : reject(new Error('ff ' + c))));
});
await rm(OUT, { recursive: true, force: true });
console.log('wrote', MP4);
