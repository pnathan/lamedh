// Run the web build under node.
//   node js/node.mjs           # smoke test (CI)
//   node js/node.mjs bench     # measurements
import { createRequire } from 'node:module';
import { bench, smoke } from './bench.mjs';

const { WebGame } = createRequire(import.meta.url)('../pkg-node/wasm_game.js');
if (process.argv[2] === 'bench') bench(WebGame, 'wasm-node', console.log);
else console.log('smoke ok', smoke(WebGame));
