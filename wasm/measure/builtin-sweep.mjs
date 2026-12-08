// Builtin audit for the WASM support page (#618): call every kernel builtin
// with a handful of argument shapes, with every capability granted, and report
// each call that traps the instance. A trap is the failure mode that matters:
// an error is an ordinary Lisp condition, a trap kills the instance.
//   node wasm/measure/builtin-sweep.mjs [--wasm PATH]
// Builtin names are scraped from src/environment.rs.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { LamedhWasm } from '../lamedh.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const args = process.argv.slice(2);
const wi = args.indexOf('--wasm');
const wasmPath = wi >= 0 ? args[wi + 1] : join(ROOT, 'wasm/target/wasm32-unknown-unknown/release/lamedh_wasm.wasm');

const src = readFileSync(join(ROOT, 'src/environment.rs'), 'utf8');
const names = [
  ...new Set([
    ...[...src.matchAll(/^\s*"([A-Z0-9!*<>=\/+-]+)"\.to_string\(\),/gm)].map((m) => m[1]),
    ...[...src.matchAll(/env\.set\("([A-Z0-9!*<>=\/+-]+)"/g)].map((m) => m[1]),
  ]),
].sort();
const SHAPES = ['', '1', '"x"', '"x" "y"', '1 2', "'(1 2)", '"/tmp" 1'];
// These set per-thread interpreter state (a fuel budget, a depth limit) that
// would make every later call in the sweep fail before it runs.
const SKIP = new Set(['KERNEL-FUEL-SET!', 'SET-EVAL-DEPTH-LIMIT!']);

const w = await LamedhWasm.load(wasmPath);
w.x.lamedh_enable_all_capabilities();
const trapped = [];
for (const name of names.filter((n) => !SKIP.has(n))) {
  for (const a of SHAPES) {
    const call = `(${name}${a ? ' ' + a : ''})`;
    // One persistent world; a fresh one only after a trap (the loader
    // re-instantiates the module), so calls may see earlier calls' effects.
    const r = w.eval(`(errorset '${call})`);
    if (r.trap) {
      trapped.push(`${call}  =>  ${r.out}`);
      w.x.lamedh_enable_all_capabilities();
    }
  }
}
console.log(`swept ${names.length - SKIP.size} builtins x ${SHAPES.length} argument shapes; ${trapped.length} trapping calls`);
for (const t of trapped) console.log(t);
process.exit(trapped.length ? 1 : 0);
