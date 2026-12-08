import { createRequire } from 'node:module';
import { mkdir, readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawn } from 'node:child_process';

const __dirname = fileURLToPath(new URL('.', import.meta.url));
const require = createRequire(join(
  process.env.USERPROFILE || '',
  '.claude',
  'skills',
  'bang-motion',
  'package.json',
));
const puppeteer = require('puppeteer');
const FPS = Number(process.env.FPS || 24);
const SCALE = Number(process.env.SCALE || 0.5); // 960x540 for faster dogfood
const OUT = process.env.OUT || join(__dirname, 'frames');
const MP4 = process.env.MP4 || join(__dirname, 'unable-to-wander.mp4');

const mime = {
  '.html': 'text/html',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.png': 'image/png',
  '.css': 'text/css',
  '.js': 'text/javascript',
  '.md': 'text/plain',
};

const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://127.0.0.1');
  let p = url.pathname === '/' ? '/index.html' : url.pathname;
  try {
    const data = await readFile(join(__dirname, p));
    res.writeHead(200, { 'Content-Type': mime[extname(p)] || 'application/octet-stream' });
    res.end(data);
  } catch {
    res.writeHead(404);
    res.end('missing');
  }
});

await new Promise((r) => server.listen(5188, '127.0.0.1', r));
await mkdir(OUT, { recursive: true });

const browser = await puppeteer.launch({
  headless: 'new',
  executablePath:
    process.env.PUPPETEER_EXECUTABLE_PATH ||
    'C:\\\\Program Files\\\\Google\\\\Chrome\\\\Application\\\\chrome.exe',
  args: ['--enable-gpu', '--use-gl=angle', '--enable-webgl', '--ignore-gpu-blocklist'],
});
const page = await browser.newPage();
await page.setViewport({
  width: Math.round(1920 * SCALE),
  height: Math.round(1080 * SCALE),
  deviceScaleFactor: 1,
});
await page.goto('http://127.0.0.1:5188/index.html?clean=1', { waitUntil: 'networkidle0' });
await page.waitForFunction('window.OPENER && window.OPENER.ready', { timeout: 60000 });
await page.evaluate(() => document.fonts.ready);
await page.evaluate(() => { window.OPENER.tl.pause(0); });

const DURATION = await page.evaluate(() => window.OPENER.DURATION);
const total = Math.ceil(DURATION * FPS);
console.log(`${total} frames @ ${FPS}fps (${DURATION}s) scale=${SCALE}`);

for (let i = 0; i < total; i++) {
  const t = i / FPS;
  await page.evaluate(async (time) => {
    (window.OPENER.seek || ((x) => window.OPENER.tl.time(x)))(time);
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  }, t);
  await page.screenshot({
    path: join(OUT, `f${String(i).padStart(5, '0')}.png`),
    type: 'png',
  });
  if (i % FPS === 0) process.stdout.write(`\r${i}/${total}`);
}
console.log('\nencoding…');
await browser.close();
server.close();

await new Promise((resolve, reject) => {
  const ff = spawn(
    'ffmpeg',
    [
      '-y',
      '-framerate',
      String(FPS),
      '-i',
      join(OUT, 'f%05d.png'),
      '-c:v',
      'libx264',
      '-pix_fmt',
      'yuv420p',
      '-crf',
      '18',
      MP4,
    ],
    { stdio: 'inherit' },
  );
  ff.on('exit', (code) => (code === 0 ? resolve() : reject(new Error('ffmpeg ' + code))));
});
console.log('wrote', MP4);
