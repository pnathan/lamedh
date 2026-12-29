// Recursion-depth measurements for the WASM stack contract (#619), shared by
// the node entry point (depth.mjs) and the browser one (browser.mjs).
//
// For each recursion shape it reports: the deepest n that succeeds with the
// shipped default limits; what happens at n = 200,000 with the defaults (it
// must be an error, never a trap); and, with both depth limits lifted, the
// first n that traps the instance ("none" when the stack guard turns every
// overflow into an error).

// Each shape: setup source, and a function from n to the probe expression.
export const SHAPES = {
  'untyped self-recursion': ['(defun d (n) (if (= n 0) 0 (+ 1 (d (- n 1)))))', (n) => `(d ${n})`],
  'via funcall': ['(defun f (g n) (if (= n 0) 0 (+ 1 (funcall g g (- n 1)))))', (n) => `(f #'f ${n})`],
  'via mapcar': ['(defun m (n) (if (= n 0) 0 (+ 1 (car (mapcar (lambda (k) (m k)) (list (- n 1)))))))', (n) => `(m ${n})`],
  'via let/cond': ['(defun c (n) (let ((k (- n 1))) (cond ((< k 0) 0) (t (+ 1 (c k))))))', (n) => `(c ${n})`],
  'typed (defun-typed)': ['(defun-typed (td int64) ((n int64)) (if (= n 0) 0 (+ 1 (td (- n 1)))))', (n) => `(td ${n})`],
  'print nested list': ['(defun nest (n) (let ((x nil)) (dotimes (i n) (setq x (list x))) x))', (n) => `(length (prin1-to-string (nest ${n})))`],
  'read nested list': ['', (n) => `(length (read-from-string "${'('.repeat(n)}${')'.repeat(n)}"))`],
  'free a long list': ['', (n) => `(progn (make-list ${n}) 1)`],
  'equal nested list': ['(defun nest2 (n) (let ((x nil)) (dotimes (i n) (setq x (list x))) x))', (n) => `(equal (nest2 ${n}) (nest2 ${n}))`],
};

function probe(w, setup, expr, n) {
  w.reinstantiate();
  if (setup) w.eval(setup);
  return w.eval(expr(n));
}

// Largest n in [1, cap] for which `good(probe(n))`, assuming monotonicity.
function search(w, setup, expr, good, cap = 1 << 21) {
  let lo = 0, hi = 1;
  while (hi <= cap && good(probe(w, setup, expr, hi))) { lo = hi; hi *= 2; }
  if (hi > cap) return `>=${lo}`;
  while (hi - lo > Math.max(1, lo >> 6)) {
    const mid = (lo + hi) >> 1;
    if (good(probe(w, setup, expr, mid))) lo = mid; else hi = mid;
  }
  return lo;
}

const fmt = (r) => (r.trap ? 'TRAP' : r.ok ? 'ok' : `error (${r.out.replace(/^Error: /, '').slice(0, 40)})`);
export function runShapes(w, log) {
  log('shape | deepest n that succeeds (defaults) | n=200000 (defaults) | first trap, limits lifted');
  for (const [name, [setup, expr]] of Object.entries(SHAPES)) {
    w.limits = {};
    const okDefaults = search(w, setup, expr, (r) => r.ok);
    const deep = fmt(probe(w, setup, expr, 200000));
    w.limits = { eval: 1 << 30, typed: 1 << 30 };
    const noTrap = search(w, setup, expr, (r) => !r.trap);
    const firstTrap = typeof noTrap === 'string' ? 'none' : String(noTrap + 1);
    w.limits = {};
    log(`${name} | ${okDefaults} | ${deep} | ${firstTrap}`);
  }
}

// The CI check: with the shipped defaults, n = 200,000 of every shape must
// return (a value or an error) without trapping. Returns the shapes that trap.
export function trappingShapes(w) {
  w.limits = {};
  return Object.entries(SHAPES)
    .filter(([, [setup, expr]]) => probe(w, setup, expr, 200000).trap)
    .map(([name]) => name);
}
