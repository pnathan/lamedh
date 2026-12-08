#!/usr/bin/env node
// Conformance runner for a wasm32 build of the Rust interpreter (#653).
//
// Build the harness, then run from the repo root:
//
//   (cd wasm && cargo build --release --target wasm32-unknown-unknown)
//   node conformance/ports/run-wasm.mjs [--wasm PATH] [--verbose]
//
// The harness (wasm/) is the library built for wasm32-unknown-unknown with
// --no-default-features, the supported WASM configuration (docs/wasm.md). Case
// files are parsed by Lamedh's own reader inside the module. Each case runs in
// a fresh standard-library world, as in tests/test_conformance.rs.
//
// Prints PASS / KNOWN-FAIL / FAIL / STALE per case and a summary. Exit status:
//   0  every case passes, or fails and is listed in wasm-known-divergences.txt
//   1  a case fails and is not listed (regression), a listed case now passes
//      (stale entry), an ID repeats, the case count is not EXPECTED_TOTAL, or
//      a case trapped the instance.

import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { LamedhWasm } from '../../wasm/lamedh.mjs';

const EXPECTED_TOTAL = 144;
const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, '..', '..');

const args = process.argv.slice(2);
const verbose = args.includes('--verbose');
const wi = args.indexOf('--wasm');
const wasmPath =
  wi >= 0 ? args[wi + 1] : join(ROOT, 'wasm/target/wasm32-unknown-unknown/release/lamedh_wasm.wasm');

function readAllowlist(path) {
  return readFileSync(path, 'utf8')
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l && !l.startsWith('#'));
}

const lamedh = await LamedhWasm.load(wasmPath);
const t0 = performance.now();
lamedh.init();
const initMs = performance.now() - t0;

const casesDir = join(ROOT, 'conformance/cases');
const cases = [];
let skipped = 0;
for (const name of readdirSync(casesDir).filter((n) => n.endsWith('.lisp')).sort()) {
  const parsed = lamedh.parseCases(readFileSync(join(casesDir, name), 'utf8'));
  if (name.startsWith('99-')) skipped += parsed.length;
  else cases.push(...parsed);
}

const allow = readAllowlist(join(HERE, 'wasm-known-divergences.txt'));
const ids = cases.map((c) => c[0]);
const dups = [...new Set(ids.filter((id, i) => ids.indexOf(id) !== i))].sort();

let pass = 0;
let known = 0;
const regress = [];
const stale = [];
const trapped = [];
const t1 = performance.now();
for (const [id, , src, expect] of cases) {
  const r = lamedh.evalFresh(src);
  if (r.trap) trapped.push(id);
  const got = r.trap ? 'TRAP' : r.ok ? r.out : 'ERROR';
  const ok = got === expect;
  const listed = allow.includes(id);
  if (ok && listed) {
    stale.push(id);
    console.log(`STALE ${id} (allowlisted but now passes)`);
  } else if (ok) {
    pass += 1;
    console.log(`PASS ${id}`);
  } else {
    if (listed) {
      known += 1;
      console.log(`KNOWN-FAIL ${id}`);
    } else {
      regress.push(id);
      console.log(`FAIL ${id}`);
    }
    if (!listed || verbose) {
      console.log(`  src:  ${src}\n  want: ${expect}\n  got:  ${got}`);
      if (r.trap) console.log(`  trap: ${r.out}`);
    }
  }
}
const runMs = performance.now() - t1;
for (const id of allow) {
  if (!ids.includes(id)) {
    stale.push(id);
    console.log(`STALE ${id} (allowlisted but no such case)`);
  }
}

console.log(
  `WASM-CONFORMANCE total=${cases.length} pass=${pass} known-fail=${known} ` +
    `regress=${regress.length} stale=${stale.length} traps=${trapped.length} ` +
    `skipped-disputed=${skipped} stdlib-load-ms=${initMs.toFixed(0)} run-ms=${runMs.toFixed(0)}`,
);
if (dups.length) console.log('DUPLICATE IDs:', dups.join(' '));
if (cases.length !== EXPECTED_TOTAL) console.log(`case count ${cases.length}, expected ${EXPECTED_TOTAL}`);
const bad = regress.length || stale.length || dups.length || trapped.length || cases.length !== EXPECTED_TOTAL;
process.exit(bad ? 1 : 0);
