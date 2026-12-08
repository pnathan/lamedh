// #672 design study: the prototype wasm tier for typed code, under node.
//
//   (cd wasm && cargo build --release --target wasm32-unknown-unknown --features wasm-tier)
//   node wasm/measure/typed-tier.mjs
//
// For each kernel: closure tier, emitted wasm tier, and an AOT stand-in (the
// same kernel hand-written in Rust, compiled into the harness) installed in
// the same table slot. Prints ns per element (best of REPS) and checks every
// tier returns the same printed value and leaves the same array contents.
import { LamedhWasm } from '../lamedh.mjs';
import { fileURLToPath } from 'node:url';

const here = fileURLToPath(new URL('.', import.meta.url));
const l = await LamedhWasm.load(`${here}../target/wasm32-unknown-unknown/release/lamedh_wasm.wasm`);
l.init();
const x = l.x;
if (!x.__indirect_function_table) throw new Error('build with --features wasm-tier');
const N = Number(process.env.N ?? 100000);
const REPS = Number(process.env.REPS ?? 15);

function ev(src) {
  const r = l.eval(src);
  if (!r.ok) throw new Error(`${src}: ${r.out}`);
  return r.out;
}
function withName(fn, name) {
  const enc = new TextEncoder().encode(name);
  const p = x.lamedh_alloc(enc.length);
  new Uint8Array(x.memory.buffer, p, enc.length).set(enc);
  const r = fn(p, enc.length);
  x.lamedh_free(p, enc.length);
  return r;
}
function out() {
  return new Uint8Array(x.memory.buffer, x.lamedh_out_ptr(), x.lamedh_out_len()).slice();
}
const table = x.__indirect_function_table;
const imports = { env: { memory: x.memory, table } };

// Emit, compile, instantiate, append to the table, install. Returns timings.
function wasmTier(name) {
  const t0 = performance.now();
  if (withName(x.lamedh_wasm_emit, name) !== 0) throw new Error(new TextDecoder().decode(out()));
  const bytes = out();
  const t1 = performance.now();
  const mod = new WebAssembly.Module(bytes);
  const inst = new WebAssembly.Instance(mod, imports);
  const idx = table.grow(1);
  table.set(idx, inst.exports.f);
  const t2 = performance.now();
  if (withName((p, n) => x.lamedh_wasm_install(p, n, idx), name) !== 0) throw new Error('install');
  return { bytes: bytes.length, emitMs: t1 - t0, instMs: t2 - t1 };
}
function install(name, idx) {
  if (withName((p, n) => x.lamedh_wasm_install(p, n, idx), name) !== 0) throw new Error('install');
}
function time(form) {
  let best = Infinity, v;
  for (let r = 0; r < REPS; r++) {
    const t = performance.now();
    v = ev(form);
    best = Math.min(best, performance.now() - t);
  }
  return { ns: (best * 1e6) / N, v };
}

ev(`
(defun* dot-t (a (array float64)) (b (array float64)) (n int64) float64
  (let ((acc 0.0) (i 0))
    (while (< i n) (setq acc (+ acc (* (aref a i) (aref b i)))) (setq i (+ i 1)))
    acc))
(defun* fill-t (a (array float64)) (b (array float64)) (n int64) int64
  (let ((i 0))
    (while (< i n) (aset a i (* 0.5 (float i))) (aset b i 2.0) (setq i (+ i 1)))
    i))
(defun-typed (dot32 float32) ((a (array float32)) (b (array float32)))
  (let ((s 0f0)) (dotimes (i (array-length* a)) (setq s (+ s (* (aref a i) (aref b i))))) s))
(defun-typed (fill32 int64) ((a (array float32)) (b (array float32)))
  (dotimes (i (array-length* a)) (aset a i (* 0.5f0 (float32 i))) (aset b i 2f0))
  (array-length* a))
(defun-typed (fill-oob int64) ((a (array float64)) (n int64))
  (let ((i 0)) (while (< i n) (aset a i 1.0) (setq i (+ i 1))) i))
(defun-typed (iarith int64) ((x int64) (y int64))
  (+ (* x y) (+ (/ x y) (+ (mod x y) (rem x y)))))
(setq *a* (typed-array ${N} 'float64)) (setq *b* (typed-array ${N} 'float64))
(setq *f* (typed-array ${N} 'float32)) (setq *g* (typed-array ${N} 'float32))
(setq *s* (typed-array 4 'float64))`);

const kernels = [
  { name: 'fill-t', form: `(fill-t *a* *b* ${N})`, aot: 1, check: '(list (aref *a* 7) (aref *a* (- (array-length* *a*) 1)) (aref *b* 3))' },
  { name: 'dot-t', form: `(dot-t *a* *b* ${N})`, aot: 0 },
  { name: 'fill32', form: '(fill32 *f* *g*)', aot: 3, check: '(list (aref *f* 7) (aref *f* (- (array-length* *f*) 1)) (aref *g* 3))' },
  { name: 'dot32', form: '(dot32 *f* *g*)', aot: 2 },
];

console.log(`node ${process.version}, N=${N}, best of ${REPS}; ns/element`);
console.log('kernel   closure   wasm-tier   aot-rust   wasm module   emit+instantiate');
for (const k of kernels) {
  install(k.name, 0); // closure tier
  const c = time(k.form);
  const cc = k.check && ev(k.check);
  const info = wasmTier(k.name);
  const w = time(k.form);
  const wc = k.check && ev(k.check);
  install(k.name, x.lamedh_aot_index(k.aot));
  const a = time(k.form);
  const ac = k.check && ev(k.check);
  if (process.env.SHOW) console.log(k.name, c.v, w.v, a.v, cc, wc, ac);
  const same = c.v === w.v && c.v === a.v && cc === wc && cc === ac;
  console.log(
    `${k.name.padEnd(8)} ${c.ns.toFixed(2).padStart(7)}   ${w.ns.toFixed(2).padStart(9)}   ${a.ns.toFixed(2).padStart(8)}   ${String(info.bytes).padStart(7)} B     ${(info.emitMs * 1000).toFixed(0)} us + ${(info.instMs * 1000).toFixed(0)} us   ${same ? 'same results' : `MISMATCH ${c.v} ${w.v} ${a.v} ${cc} ${wc} ${ac}`}`,
  );
  install(k.name, 0);
}

// Semantics: errors and flags must match the closure tier.
const cases = [
  ['fill-oob', `(fill-oob *s* 6)`],
  ['iarith', '(iarith 7 -2)'],
  ['iarith', '(iarith 9223372036854775807 2)'],
  ['iarith', '(iarith 5 0)'],
  ['iarith', '(iarith -9223372036854775808 -1)'],
];
let bad = 0;
for (const [name, form] of cases) {
  install(name, 0);
  const c = l.eval(`(list ${form} (aref *s* 3))`);
  wasmTier(name);
  const w = l.eval(`(list ${form} (aref *s* 3))`);
  install(name, 0);
  const ok = c.ok === w.ok && c.out === w.out;
  if (!ok) bad++;
  console.log(`${ok ? 'agree   ' : 'DISAGREE'} ${form}: closure ${c.ok ? '' : 'error '}${c.out} | wasm ${w.ok ? '' : 'error '}${w.out}`);
}
process.exitCode = bad ? 1 : 0;

// The wasm-game kernels (#670): per-call time and whole-state agreement.
{
  const { readFileSync } = await import('node:fs');
  const { createHash } = await import('node:crypto');
  ev(readFileSync(`${here}../../examples/wasm-game/lisp/game.lisp`, 'utf8'));
  ev(readFileSync(`${here}typed-tier-game.lisp`, 'utf8'));
  const K = 50;
  const games = [
    ['particles-step!', `(game-particles ${K})`],
    ['pose-skeleton!', `(game-skeleton ${K})`],
  ];
  console.log(`\ngame kernel       closure ms/call   wasm-tier ms/call   state digest (after ${K} calls from reset)`);
  for (const [name, form] of games) {
    const run = () => {
      ev('(game-reset)');
      const t = performance.now();
      ev(form);
      const ms = (performance.now() - t) / K;
      const digest = createHash('sha256').update(ev('(game-state)')).digest('hex').slice(0, 12);
      return { ms, digest };
    };
    const best = () => {
      const rs = Array.from({ length: 5 }, run);
      return { ms: Math.min(...rs.map((r) => r.ms)), digest: rs[0].digest };
    };
    install(name, 0);
    const c = best();
    const info = wasmTier(name);
    const w = best();
    install(name, 0);
    console.log(
      `${name.padEnd(16)} ${c.ms.toFixed(4).padStart(10)}        ${w.ms.toFixed(4).padStart(10)}      ${c.digest} ${c.digest === w.digest ? '==' : '!='} ${w.digest}  (${info.bytes} B module)`,
    );
    if (c.digest !== w.digest) process.exitCode = 1;
  }
}
