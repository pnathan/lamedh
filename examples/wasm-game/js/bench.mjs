// The web build's measurements, matching src/bin/native.rs line for line.
// Host-agnostic: pass the wasm-bindgen module's WebGame class and a log fn.
export const PARTICLES = 10_000;
export const BONES = 64;
export const NPCS = 500;
export const FRAMES = 60;

export function bench(WebGame, tier, log) {
  const now = () => performance.now();
  let t = now();
  let g = new WebGame(PARTICLES, BONES, NPCS);
  log(`${tier} startup_ms ${(now() - t).toFixed(1)}`);

  for (let i = 0; i < 5; i++) g.frame(1 / 60);
  const dt = Math.fround(1 / 60);
  const perFrame = (label, f) => {
    const t = now();
    for (let i = 0; i < FRAMES; i++) f();
    log(`${tier} ${label}_ms ${((now() - t) / FRAMES).toFixed(3)}`);
  };
  perFrame('think_500_npcs', () => g.think());
  perFrame('skeleton_64_bones', () => g.pose_skeleton(1));
  perFrame('particles_10k', () => g.step_particles(dt));
  perFrame('skeleton_64_bones_untyped', () => g.pose_skeleton_untyped(1));
  perFrame('particles_10k_untyped', () => g.step_particles_untyped(dt));

  const perCall = (label, k, f) => {
    const t = now();
    f(k);
    log(`${tier} ${label}_ns ${(((now() - t) * 1e6) / k).toFixed(0)}`);
  };
  perCall('host_to_lisp_fnhandle', 100_000, (k) => g.call_nop(k));
  perCall('host_to_lisp_eval_str', 10_000, (k) => g.eval_nop(k));
  perCall('lisp_to_host_builtin', 100_000, (k) => g.lisp_calls_host(k));
  perCall('typed_lisp_to_host_intrinsic', 100_000, (k) => g.typed_lisp_calls_host(k));
  // JS -> wasm -> Lisp, one crossing per call (what a JS game loop pays).
  perCall('js_to_lisp_per_call', 20_000, (k) => {
    for (let i = 0; i < k; i++) g.call_nop(1);
  });
  g.free();

  g = new WebGame(PARTICLES, BONES, NPCS);
  for (let i = 0; i < FRAMES; i++) g.frame(dt);
  log(`${tier} checksum ${g.checksum().toFixed(6)}`);
  g.free();
}

// A short smoke run for CI: frames, the zero-copy views, the checksum.
export function smoke(WebGame) {
  const g = new WebGame(1000, 8, 50);
  const dt = Math.fround(1 / 60);
  for (let i = 0; i < 30; i++) g.frame(dt);
  let n = 0;
  let minY = Infinity;
  g.with_positions((xs, ys) => {
    n = xs.length;
    for (const y of ys) minY = Math.min(minY, y);
  });
  let bones = 0;
  g.with_bone_matrices((m) => (bones = m.length / 16));
  const sum = g.checksum();
  g.free();
  if (n !== 1000 || bones !== 8 || !(minY >= 0) || !Number.isFinite(sum)) {
    throw new Error(`smoke failed: n=${n} bones=${bones} minY=${minY} checksum=${sum}`);
  }
  return { particles: n, bones, checksum: sum };
}
