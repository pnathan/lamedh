// Runs a wasm32-wasip1 build of wasm-bench under node's WASI.
// Usage: node run-wasi.mjs path/to/wasm-bench.wasm [reps]
import { readFile } from 'node:fs/promises';
import { WASI } from 'node:wasi';
import { argv } from 'node:process';

const wasi = new WASI({ version: 'preview1', args: ['wasm-bench', ...argv.slice(3)], env: {} });
const module = await WebAssembly.compile(await readFile(argv[2]));
const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
wasi.start(instance);
