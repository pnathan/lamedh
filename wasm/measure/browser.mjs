// Browser entry point for the depth measurements (depth-core.mjs): runs them
// in headless Chromium, on the page's main thread and in a module Worker.
//   node wasm/measure/browser.mjs [--wasm PATH]
// Needs Playwright with a Chromium build (`require('playwright')`).
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { dirname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const args = process.argv.slice(2);
const wi = args.indexOf('--wasm');
const wasmRel = wi >= 0 ? args[wi + 1] : 'wasm/target/wasm32-unknown-unknown/release/lamedh_wasm.wasm';
const { chromium } = createRequire(import.meta.url)('playwright');

const TYPES = { '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.html': 'text/html' };
const runner = `
  import { LamedhWasm } from '/wasm/lamedh.mjs';
  import { runShapes } from '/wasm/measure/depth-core.mjs';
  export async function run(log) {
    const bytes = await (await fetch('/${wasmRel}')).arrayBuffer();
    runShapes(await LamedhWasm.fromBytes(bytes), log);
  }`;
const pages = {
  '/runner.mjs': runner,
  '/worker.mjs': `import { run } from '/runner.mjs';
    run((l) => postMessage(l)).then(() => postMessage(null));`,
  '/index.html': '<!doctype html><title>depth</title>',
};

const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x').pathname;
  try {
    const body = pages[url] ?? (await readFile(join(ROOT, normalize(url))));
    const ext = url.slice(url.lastIndexOf('.'));
    res.writeHead(200, { 'content-type': TYPES[ext] ?? 'application/octet-stream' });
    res.end(body);
  } catch {
    res.writeHead(404).end();
  }
}).listen(0);
const base = `http://127.0.0.1:${server.address().port}`;

const browser = await chromium.launch();
const page = await browser.newPage();
await page.goto(`${base}/index.html`);
console.log(`# ${browser.version()} main thread`);
for (const l of await page.evaluate(async () => {
  const out = [];
  const { run } = await import('/runner.mjs');
  await run((l) => out.push(l));
  return out;
})) console.log(l);
console.log(`# ${browser.version()} module Worker`);
for (const l of await page.evaluate(
  () =>
    new Promise((resolve) => {
      const out = [];
      const w = new Worker('/worker.mjs', { type: 'module' });
      w.onmessage = (e) => (e.data === null ? resolve(out) : out.push(e.data));
    }),
)) console.log(l);
await browser.close();
server.close();
