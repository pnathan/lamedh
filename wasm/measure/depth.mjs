// Node entry point for the depth measurements; see depth-core.mjs.
//   node wasm/measure/depth.mjs [--wasm PATH] [--check]
// --check only verifies that no shape traps with the default limits (CI).
import { LamedhWasm } from '../lamedh.mjs';
import { runShapes, trappingShapes } from './depth-core.mjs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const args = process.argv.slice(2);
const wi = args.indexOf('--wasm');
const wasmPath = wi >= 0 ? args[wi + 1] : join(ROOT, 'wasm/target/wasm32-unknown-unknown/release/lamedh_wasm.wasm');

const w = await LamedhWasm.load(wasmPath);
if (args.includes('--check')) {
  const bad = trappingShapes(w);
  console.log(bad.length ? `TRAP with default limits: ${bad.join(', ')}` : 'no shape traps with the default limits');
  process.exit(bad.length ? 1 : 0);
}
runShapes(w, console.log);
