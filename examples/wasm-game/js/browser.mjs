// Run the web build in headless Chromium: the measurements on the page's main
// thread and in a module Worker, then a screenshot of web/index.html.
//   node js/browser.mjs [screenshot.png]
// Needs Playwright with a Chromium build (`require('playwright')`).
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { dirname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const { chromium } = createRequire(import.meta.url)('playwright');
const TYPES = { '.mjs': 'text/javascript', '.js': 'text/javascript', '.wasm': 'application/wasm', '.html': 'text/html' };
const pages = {
  '/bench.html': '<!doctype html><title>bench</title>',
  '/worker.mjs': `import init, { WebGame } from '/pkg-web/wasm_game.js';
    import { bench } from '/js/bench.mjs';
    await init();
    bench(WebGame, 'wasm-chromium-worker', (l) => postMessage(l));
    postMessage(null);`,
};
const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x').pathname;
  try {
    const body = pages[url] ?? (await readFile(join(ROOT, normalize(url))));
    res.writeHead(200, { 'content-type': TYPES[url.slice(url.lastIndexOf('.'))] ?? 'application/octet-stream' });
    res.end(body);
  } catch {
    res.writeHead(404).end();
  }
}).listen(0);
const base = `http://127.0.0.1:${server.address().port}`;

const browser = await chromium.launch();
const page = await browser.newPage();
page.on('pageerror', (e) => console.error('page error:', e.message));
await page.goto(`${base}/bench.html`);
console.log(`# Chromium ${browser.version()}`);
const main = await page.evaluate(async () => {
  const out = [];
  const { default: init, WebGame } = await import('/pkg-web/wasm_game.js');
  const { bench } = await import('/js/bench.mjs');
  await init();
  bench(WebGame, 'wasm-chromium', (l) => out.push(l));
  return out;
});
main.forEach((l) => console.log(l));
const worker = await page.evaluate(
  () =>
    new Promise((resolve) => {
      const out = [];
      const w = new Worker('/worker.mjs', { type: 'module' });
      w.onmessage = (e) => (e.data === null ? resolve(out) : out.push(e.data));
    }),
);
worker.forEach((l) => console.log(l));

if (process.argv[2]) {
  const demo = await browser.newPage({ viewport: { width: 960, height: 540 }, deviceScaleFactor: 2 });
  demo.on('pageerror', (e) => console.error('demo error:', e.message));
  await demo.goto(`${base}/web/index.html`);
  await demo.waitForFunction(() => /frame [1-9]\d{2}/.test(document.getElementById('hud').textContent), null, { timeout: 60000 });
  await demo.screenshot({ path: process.argv[2] });
  console.log(`screenshot: ${process.argv[2]}`);
}
await browser.close();
server.close();
