// Loader for the lamedh-wasm harness (wasm/src/lib.rs), for node and browsers.
// No dependencies.
//
//   const lamedh = await LamedhWasm.load('wasm/target/wasm32-unknown-unknown/release/lamedh_wasm.wasm');
//   lamedh.eval('(+ 1 2)')       // => { ok: true, out: '3' }
//
// A trap (stack overflow, Rust panic) leaves an instance unusable: WebAssembly
// cannot unwind, so RefCell borrows held at the trap are never released. Every
// call here catches the trap, drops the instance, and instantiates the module
// again, which costs a fresh standard-library load. The call then reports
// { ok: false, trap: true, out: <message> }.

const enc = new TextEncoder();
const dec = new TextDecoder();

export class LamedhWasm {
  /** Load from a file path (node only). */
  static async load(path) {
    const { readFileSync } = await import('node:fs');
    return LamedhWasm.fromBytes(readFileSync(path));
  }

  /** Load from the module's bytes (any host: node, a browser, a worker). */
  static async fromBytes(bytes) {
    const module = await WebAssembly.compile(bytes);
    const w = new LamedhWasm(module);
    w.reinstantiate();
    return w;
  }

  constructor(module) {
    this.module = module;
    this.traps = 0;
    this.limits = {};
  }

  reinstantiate() {
    this.x = new WebAssembly.Instance(this.module, {}).exports;
    // A new instance has default limits; restore the ones the caller set.
    if (this.limits.eval !== undefined) this.x.lamedh_set_eval_depth_limit(this.limits.eval);
    if (this.limits.typed !== undefined) this.x.lamedh_set_typed_call_depth_limit(this.limits.typed);
  }

  init() {
    this.x.lamedh_init();
  }

  setEvalDepthLimit(n) {
    this.limits.eval = n;
    this.x.lamedh_set_eval_depth_limit(n);
  }

  setTypedCallDepthLimit(n) {
    this.limits.typed = n;
    this.x.lamedh_set_typed_call_depth_limit(n);
  }

  #call(fn, text) {
    const bytes = enc.encode(text);
    try {
      const ptr = this.x.lamedh_alloc(bytes.length);
      new Uint8Array(this.x.memory.buffer, ptr, bytes.length).set(bytes);
      const status = this.x[fn](ptr, bytes.length);
      this.x.lamedh_free(ptr, bytes.length);
      const out = dec.decode(
        new Uint8Array(this.x.memory.buffer, this.x.lamedh_out_ptr(), this.x.lamedh_out_len()),
      );
      return { ok: status === 0, trap: false, out };
    } catch (e) {
      if (!(e instanceof WebAssembly.RuntimeError || e instanceof RangeError)) throw e;
      this.traps += 1;
      this.reinstantiate();
      return { ok: false, trap: true, out: `${e.constructor.name}: ${e.message}` };
    }
  }

  /** Evaluate in the instance's persistent world. */
  eval(src) {
    return this.#call('lamedh_eval', src);
  }

  /** Evaluate in a fresh standard-library world (conformance semantics). */
  evalFresh(src) {
    return this.#call('lamedh_eval_fresh', src);
  }

  /** Parse a conformance case file: [[id, spec, source, expect], ...]. */
  parseCases(text) {
    const r = this.#call('lamedh_parse_cases', text);
    if (!r.ok) throw new Error(r.out);
    return JSON.parse(r.out);
  }
}
