import { createRequire } from 'node:module';
import { mkdir, readFile, rm } from 'node:fs/promises';
import { createServer } from 'node:http';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawn } from 'node:child_process';

const __dirname = fileURLToPath(new URL('.', import.meta.url));
const require = createRequire(join(process.env.USERPROFILE || '', '.claude', 'skills', 'bang-motion', 'package.json'));
const puppeteer = require('puppeteer');

const FPS = Number(process.env.FPS || 12);
const SCALE = Number(process.env.SCALE || 0.5);
const START = Number(process.env.START || 0);
const END = Number(process.env.END || 9);
const MP4 = process.env.MP4 || join(__dirname, `clip-${START}-${END}.mp4`);
const OUT = process.env.OUT || join(__dirname, `frames-${START}-${END}`);
const PORT = Number(process.env.PORT || 5192);

const mime = { '.html': 'text/html', '.jpg': 'image/jpeg', '.png': 'image/png', '.css': 'text/css', '.js': 'text/javascript', '.md': 'text/plain' };
const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://127.0.0.1');
  let p = url.pathname === '/' ? '/index.html' : url.pathname;
  try {
    const data = await readFile(join(__dirname, p));
    res.writeHead(200, { 'Content-Type': mime[extname(p)] || 'application/octet-stream', 'Cache-Control': 'no-store' });
    res.end(data);
  } catch { res.writeHead(404); res.end('missing'); }
});
await new Promise((r) => server.listen(PORT, '127.0.0.1', r));
console.log('server', PORT);

await rm(OUT, { recursive: true, force: true });
await mkdir(OUT, { recursive: true });

console.log('launch chrome…');
const browser = await puppeteer.launch({
  headless: 'new',
  protocolTimeout: 600000,
  executablePath: process.env.PUPPETEER_EXECUTABLE_PATH || 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
  args: ['--disable-dev-shm-usage', '--no-sandbox'],
});
const page = await browser.newPage();
page.setDefaultTimeout(180000);
await page.setViewport({ width: Math.round(1920 * SCALE), height: Math.round(1080 * SCALE), deviceScaleFactor: 1 });
console.log('goto…');
await page.goto(`http://127.0.0.1:${PORT}/index.html?clean=1`, { waitUntil: 'load', timeout: 60000 });
console.log('wait OPENER…');
await page.waitForFunction('window.OPENER && window.OPENER.ready', { timeout: 30000 });
console.log('ready');
const total = Math.ceil((END - START) * FPS);
console.log(`range ${START}-${END}s → ${total} frames`, { OUT, MP4 });
for (let i = 0; i < total; i++) {
  const t = START + i / FPS;
  await page.evaluate((time) => {
    const o = window.OPENER;
    o.tl.pause();
    o.tl.time(time);
  }, t);
  await page.screenshot({
    path: join(OUT, `f${String(i).padStart(5, '0')}.png`),
    type: 'jpeg',
    quality: 70,
  });
  if (i % 12 === 0) console.log(`frame ${i}/${total} t=${t.toFixed(2)}`);
}
console.log('\nencode…');
await browser.close();
server.close();
await new Promise((resolve, reject) => {
  const ff = spawn('ffmpeg', ['-y', '-framerate', String(FPS), '-i', join(OUT, 'f%05d.png'), '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-crf', '18', MP4], { stdio: 'inherit' });
  ff.on('exit', (c) => (c === 0 ? resolve() : reject(new Error('ffmpeg ' + c))));
});
await rm(OUT, { recursive: true, force: true });
console.log('wrote', MP4);
