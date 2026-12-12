//! The "Call Me Maybe" embedder benchmark (epic #427).
//!
//! Measures what a host program pays, per call, to talk to an embedded Lamedh
//! image — each rung of the ladder an embedder can stand on today, against
//! the pure-Rust floor. Three scenarios:
//!
//! A. **Call overhead** — a trivial tick function invoked per frame, the
//!    game-loop pattern: `eval_str` (string build + parse + eval, what
//!    project-sword-and-sourcery does today) vs a pre-parsed form vs the
//!    typed-registry `jit_call` vs a plain Rust function call.
//! B. **Scalar kernel** — a sphere SDF evaluated 1M times: interpreted
//!    Lisp loop, per-sample `jit_call` into a NATIVE `defun*`, one
//!    `jit_call` running the whole loop natively, pure Rust.
//! D. **Host intrinsic** — a host accessor called once per loop iteration:
//!    interpreted loop + untyped host builtin (the only option before #430) vs
//!    a NATIVE `defun*` calling a typed host intrinsic vs pure Rust.
//! C. **Array batch** — dot product over 100k f64: interpreted list code is
//!    omitted (minutes); typed-array `defun*` NATIVE vs Rust iterator.
//! E. **Sealed bulk op** (#437) — the sphere SDF filled over a 1M-element
//!    f64 typed array: the best a script could do before (`dotimes` + `aset`
//!    in a NATIVE `defun*`, one thread) vs `par-fill!` over a sealed kernel
//!    (native code on the rayon pool), against a sequential Rust loop.
//! F. **Parallel meshing** (#432) — a 256^3 sample grid of a two-sphere SDF,
//!    one z-slab per work item, N host threads: a single `lisp-master`
//!    thread (mutex/mpsc round trip per slab — what embedders do today) vs a
//!    world per worker thread (`with_stdlib()` on each) vs one shared
//!    `NativeFnHandle` (`Send + Sync`) called from every thread, against a
//!    Rust loop on the same threads.
//!
//! Issues #423 (fast-call API) and #424 (raw native entry points) exist to
//! collapse rungs: #423 should bring rung A2/A3 cost to roughly symbol-lookup
//! + apply; #424 should bring B2 to within a hair of B4.

use std::hint::black_box;
use std::time::Instant;

use lamedh::environment::Environment;
use lamedh::jit::Value;
use lamedh::{
    LispVal, call_function, eval_all, eval_str, evaluator, fn_handle, native_entry, reader,
};

fn time<F: FnMut()>(label: &str, iters: u64, mut f: F) -> f64 {
    // One warmup pass, then the measured run.
    f();
    let start = Instant::now();
    for _ in 0..iters {
        f();
    }
    let total = start.elapsed().as_secs_f64();
    let ns = total * 1e9 / iters as f64;
    println!("{label:<58} {ns:>12.1} ns/call   ({iters} iters)");
    ns
}

/// Two-sphere union SDF: the Rust twin of `SD-TWO-T`, a leaf kernel too big
/// for the Core inliner (rung B3.5).
#[inline(never)]
fn rust_sd_two(x: f64, y: f64, z: f64) -> f64 {
    let a = (x * x + y * y + z * z).sqrt() - 1.0;
    let (dx, dy, dz) = (x - 0.5, y - 0.25, z - 0.125);
    let b = (dx * dx + dy * dy + dz * dz).sqrt() - 0.75;
    if a < b { a } else { b }
}

#[inline(never)]
fn rust_sd_sphere(x: f64, y: f64, z: f64) -> f64 {
    (x * x + y * y + z * z).sqrt() - 1.0
}

/// The host accessor of the D rung: what a game tick calls per actor.
#[inline(never)]
extern "C" fn actor_x(id: i64) -> f64 {
    (id & 1023) as f64 * 0.25
}

/// Section F's kernels: a slab of an `N^3` sample grid over [-2, 2]^3.
const F_DEFS: &str = r#"
    (defun* f-coord (i int64) (n int64) float64
      (- (* 4.0 (/ (+ (float i) 0.5) (float n))) 2.0))
    (defun* f-sd (x float64) (y float64) (z float64) float64
      (let ((a (- (sqrt (+ (* x x) (* y y) (* z z))) 1.0))
            (b (- (sqrt (+ (* (- x 0.5) (- x 0.5))
                           (* (- y 0.25) (- y 0.25))
                           (* (- z 0.125) (- z 0.125))))
                  0.75)))
        (if (< a b) a b)))
    (defun* f-slab (k int64) (n int64) float64
      (let ((acc 0.0) (j 0) (z (f-coord k n)))
        (while (< j n)
          (let ((i 0) (y (f-coord j n)))
            (while (< i n)
              (setq acc (+ acc (f-sd (f-coord i n) y z)))
              (setq i (+ i 1))))
          (setq j (+ j 1)))
        acc))
"#;

fn f_coord(i: usize, n: usize) -> f64 {
    4.0 * ((i as f64 + 0.5) / n as f64) - 2.0
}

#[inline(never)]
fn rust_slab(k: usize, n: usize) -> f64 {
    let (mut acc, z) = (0.0, f_coord(k, n));
    for j in 0..n {
        let y = f_coord(j, n);
        for i in 0..n {
            acc += rust_sd_two(f_coord(i, n), y, z);
        }
    }
    acc
}

/// Run `slabs` work items over `threads` threads (dynamic scheduling via an
/// atomic counter). `make` runs once on each worker thread and returns that
/// worker's slab function; returns (wall seconds of the work phase, mean
/// per-worker setup seconds, per-slab results in order). Setup is excluded
/// from the wall time: the clock starts once every worker is ready.
fn par_run<W: FnMut(usize) -> f64>(
    threads: usize,
    slabs: usize,
    make: impl Fn() -> W + Sync,
) -> (f64, f64, Vec<f64>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let out = std::sync::Mutex::new(vec![0.0f64; slabs]);
    let setup = std::sync::Mutex::new(0.0f64);
    let ready = std::sync::Barrier::new(threads + 1);
    let mut t0 = Instant::now();
    std::thread::scope(|sc| {
        for _ in 0..threads {
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn_scoped(sc, || {
                    let ts = Instant::now();
                    let mut work = make();
                    *setup.lock().unwrap() += ts.elapsed().as_secs_f64();
                    ready.wait();
                    loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        if k >= slabs {
                            break;
                        }
                        let v = work(k);
                        out.lock().unwrap()[k] = v;
                    }
                })
                .unwrap();
        }
        ready.wait();
        t0 = Instant::now();
    });
    (
        t0.elapsed().as_secs_f64(),
        *setup.lock().unwrap() / threads as f64,
        out.into_inner().unwrap(),
    )
}

fn main() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib_fresh();
        // D rung (#430): the same accessor as a typed host intrinsic, and as
        // a plain untyped host builtin (the only option before #430).
        env.register_typed_host_fn("ACTOR-X", actor_x as extern "C" fn(i64) -> f64);
        env.register_fn("ACTOR-X-UNTYPED", |args, _env| match args {
            [LispVal::Number(id)] => Ok(LispVal::Float((id & 1023) as f64 * 0.25)),
            _ => Err(lamedh::LispError::Generic(
                "ACTOR-X-UNTYPED: bad args".into(),
            )),
        });

        // --- definitions -----------------------------------------------------
        eval_all(
            r#"
            (setq *t* 0.0)
            (defun tick (dt) (setq *t* (+ *t* dt)))

            (defun sd-sphere (x y z)
              (- (sqrt (+ (* x x) (* y y) (* z z))) 1.0))

            (defun kernel-loop (n)
              (let ((acc 0.0) (i 0))
                (while (< i n)
                  (setq acc (+ acc (sd-sphere (* 0.001 i) 0.5 0.25)))
                  (setq i (+ i 1)))
                acc))

            (defun* tick-t (dt float64) float64 (+ dt 1.0))

            (defun* sd-sphere-t (x float64) (y float64) (z float64) float64
              (- (sqrt (+ (* x x) (* y y) (* z z))) 1.0))

            (defun* kernel-loop-t (n int64) float64
              (let ((acc 0.0) (i 0))
                (while (< i n)
                  (setq acc (+ acc (sd-sphere-t (* 0.001 (float i)) 0.5 0.25)))
                  (setq i (+ i 1)))
                acc))

            (defun* sd-two-t (x float64) (y float64) (z float64) float64
              (let ((a (- (sqrt (+ (* x x) (* y y) (* z z))) 1.0))
                    (b (- (sqrt (+ (* (- x 0.5) (- x 0.5))
                                   (* (- y 0.25) (- y 0.25))
                                   (* (- z 0.125) (- z 0.125))))
                          0.75)))
                (if (< a b) a b)))

            (defun* kernel-loop-two-t (n int64) float64
              (let ((acc 0.0) (i 0))
                (while (< i n)
                  (setq acc (+ acc (sd-two-t (* 0.001 (float i)) 0.5 0.25)))
                  (setq i (+ i 1)))
                acc))

            (defun* dot-t (a (array float64)) (b (array float64)) (n int64) float64
              (let ((acc 0.0) (i 0))
                (while (< i n)
                  (setq acc (+ acc (* (aref a i) (aref b i))))
                  (setq i (+ i 1)))
                acc))

            (defun* actors-t (n int64) float64
              (let ((acc 0.0) (i 0))
                (while (< i n)
                  (setq acc (+ acc (actor-x i)))
                  (setq i (+ i 1)))
                acc))

            (defun actors-interp (n)
              (let ((acc 0.0) (i 0))
                (while (< i n)
                  (setq acc (+ acc (actor-x-untyped i)))
                  (setq i (+ i 1)))
                acc))

            (defun* sdf-at (i int64) float64
              (sd-sphere-t (* 0.000001 (float i)) 0.5 0.25))

            (defun* sdf-fill-loop (a (array float64)) (n int64) int64
              (let ((i 0))
                (while (< i n)
                  (aset a i (sd-sphere-t (* 0.000001 (float i)) 0.5 0.25))
                  (setq i (+ i 1)))
                i))

            (defun* fill-t (a (array float64)) (b (array float64)) (n int64) int64
              (let ((i 0))
                (while (< i n)
                  (aset a i (* 0.5 (float i)))
                  (aset b i 2.0)
                  (setq i (+ i 1)))
                i))

            (defun-typed (dot32 float32) ((a (array float32)) (b (array float32)))
              (let ((s 0f0))
                (dotimes (i (array-length* a)) (setq s (+ s (* (aref a i) (aref b i)))))
                s))

            (defun-typed (fill32 int64) ((a (array float32)) (b (array float32)))
              (dotimes (i (array-length* a)) (aset a i (* 0.5f0 (float32 i))) (aset b i 2f0))
              (array-length* a))
            "#,
            &env,
        )
        .expect("definitions failed");

        for name in [
            "TICK-T",
            "SD-SPHERE-T",
            "KERNEL-LOOP-T",
            "SD-TWO-T",
            "KERNEL-LOOP-TWO-T",
            "ACTORS-T",
            "DOT-T",
            "FILL-T",
            "SDF-AT",
            "SDF-FILL-LOOP",
        ] {
            let tier = eval_str(&format!("(compiled-p '{name})"), &env)
                .map(|v| lamedh::printer::print(&v))
                .unwrap_or_else(|e| format!("err: {e}"));
            let why = eval_str(&format!("(why-not-typed '{name})"), &env)
                .map(|v| lamedh::printer::print(&v))
                .unwrap_or_default();
            println!("; {name}: tier {tier}  why-not: {why}");
            assert_eq!(tier, "NATIVE", "{name} must compile NATIVE — {why}");
        }
        println!();

        // --- A: call overhead -------------------------------------------------
        println!("A. call overhead (trivial tick fn, per frame-style call)");
        let a1 = time(
            "A1 eval_str (string+parse+eval — the game today)",
            200_000,
            || {
                black_box(eval_str("(tick 0.016666)", &env).unwrap());
            },
        );
        let form = reader::read("(tick 0.016666)", &env).unwrap();
        let a2 = time("A2 pre-parsed form, evaluator::eval", 200_000, || {
            black_box(evaluator::eval(&form, &env).unwrap());
        });
        // A2.5 (issue #423): the fast-call API — no reader, no printer, works
        // for any callable (not just a typed/NATIVE `defun*`). This calls the
        // same plain interpreted TICK as A1/A2, so the gap to A2 measures
        // exactly the string-build + parse cost `call_function` skips.
        let a2_5 = time(
            "A2.5 call_function (fast-call API, name lookup + apply)",
            500_000,
            || {
                black_box(call_function("TICK", &[LispVal::Float(0.016_666)], &env).unwrap());
            },
        );
        let tick_handle = fn_handle("TICK", &env).unwrap();
        let a2_6 = time(
            "A2.6 FnHandle::call (fast-call API, pinned symbol)",
            500_000,
            || {
                black_box(
                    tick_handle
                        .call(&[LispVal::Float(0.016_666)], &env)
                        .unwrap(),
                );
            },
        );
        let a3 = time(
            "A3 typed registry jit_call (NATIVE defun*)",
            2_000_000,
            || {
                black_box(
                    env.jit_call("TICK-T", &[Value::Float(0.016_666)])
                        .unwrap()
                        .unwrap(),
                );
            },
        );
        let jh = env.jit_fn_handle("TICK-T").expect("typed fn");
        let a3_5 = time(
            "A3.5 JitFnHandle (pinned id, scalar fast path)",
            5_000_000,
            || {
                black_box(
                    env.jit_call_handle(&jh, &[Value::Float(0.016_666)])
                        .unwrap(),
                );
            },
        );
        let a3_6 = time(
            "A3.6 JitFnHandle words (Value-free, #427)",
            5_000_000,
            || {
                black_box(
                    env.jit_call_handle_words(&jh, &[black_box(0.016_666f64).to_bits()])
                        .unwrap(),
                );
            },
        );
        black_box(a3_6);
        let mut acc = 0.0f64;
        let a4 = time("A4 pure Rust fn", 50_000_000, || {
            acc = black_box(acc + 0.016_666);
        });
        println!(
            "   ratios vs Rust: eval_str {:.0}x, preparsed {:.0}x, call_function {:.0}x, FnHandle {:.0}x, jit_call {:.0}x, jit_handle {:.0}x\n",
            a1 / a4,
            a2 / a4,
            a2_5 / a4,
            a2_6 / a4,
            a3 / a4,
            a3_5 / a4
        );

        // --- B: scalar kernel -------------------------------------------------
        println!("B. sphere-SDF kernel, 1,000,000 evaluations");
        let n = 1_000_000u64;
        let t0 = Instant::now();
        let v1 = eval_str("(kernel-loop 1000000)", &env).unwrap();
        let b1 = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!(
            "B1 interpreted lisp loop + interpreted kernel      {b1:>12.1} ns/eval   ({v1:?})"
        );

        let t0 = Instant::now();
        let mut s = 0.0;
        for i in 0..n {
            if let Value::Float(f) = env
                .jit_call(
                    "SD-SPHERE-T",
                    &[
                        Value::Float(0.001 * i as f64),
                        Value::Float(0.5),
                        Value::Float(0.25),
                    ],
                )
                .unwrap()
                .unwrap()
            {
                s += f;
            }
        }
        let b2 = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!(
            "B2 per-sample jit_call into NATIVE defun*          {b2:>12.1} ns/eval   (sum {s:.1})"
        );

        // B2.5 (issue #424): a raw native entry point — extract the compiled
        // SD-SPHERE-T once, then call its machine code directly per sample,
        // with no boxing, no membrane, no dispatch. The per-sample rung a
        // marching-cubes host loop actually wants.
        let sdf = native_entry("SD-SPHERE-T", &env).expect("extract SD-SPHERE-T");
        let t0 = Instant::now();
        let mut s25 = 0.0;
        for i in 0..n {
            s25 += sdf.call_f3(black_box(0.001 * i as f64), 0.5, 0.25);
        }
        let b2_5 = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!(
            "B2.5 per-sample raw native entry (#424)            {b2_5:>12.1} ns/eval   (sum {s25:.1})"
        );

        let t0 = Instant::now();
        let v3 = env
            .jit_call("KERNEL-LOOP-T", &[Value::Int(n as i64)])
            .unwrap()
            .unwrap();
        let b3 = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!(
            "B3 whole loop NATIVE (one jit_call)                {b3:>12.1} ns/eval   ({v3:?})"
        );

        // B3.5 (issue #438): the whole loop native, but the kernel is a leaf
        // too big to inline, so every sample is a real native->native call —
        // the call site the leaf-callee guard elision targets.
        assert!(
            native_entry("KERNEL-LOOP-TWO-T", &env).is_err(),
            "SD-TWO-T must stay a real call (not inlined) for B3.5 to measure anything"
        );
        let t0 = Instant::now();
        let v35 = env
            .jit_call("KERNEL-LOOP-TWO-T", &[Value::Int(n as i64)])
            .unwrap()
            .unwrap();
        let b3_5 = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!(
            "B3.5 whole loop NATIVE, non-inlined leaf call (#438) {b3_5:>10.1} ns/eval   ({v35:?})"
        );
        let t0 = Instant::now();
        let mut s45 = 0.0;
        for i in 0..n {
            s45 += rust_sd_two(black_box(0.001 * i as f64), 0.5, 0.25);
        }
        let b4_5 = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!(
            "B4.5 pure Rust loop, two-sphere kernel             {b4_5:>12.1} ns/eval   (sum {s45:.1})"
        );

        let t0 = Instant::now();
        let mut s4 = 0.0;
        for i in 0..n {
            s4 += rust_sd_sphere(black_box(0.001 * i as f64), 0.5, 0.25);
        }
        let b4 = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!(
            "B4 pure Rust loop                                  {b4:>12.1} ns/eval   (sum {s4:.1})"
        );
        println!(
            "   ratios vs Rust: interp {:.0}x, per-sample-call {:.0}x, raw-entry {:.1}x, native-loop {:.1}x, native-loop-leaf-call {:.1}x\n",
            b1 / b4,
            b2 / b4,
            b2_5 / b4,
            b3 / b4,
            b3_5 / b4_5
        );

        // --- D: host intrinsics (#430) -----------------------------------------
        println!("D. host accessor called per iteration, 1,000,000 iterations");
        let t0 = Instant::now();
        let d1v = eval_str("(actors-interp 1000000)", &env).unwrap();
        let d1 = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!(
            "D1 interpreted loop + untyped host builtin         {d1:>12.1} ns/iter   ({d1v:?})"
        );
        let t0 = Instant::now();
        let d2v = env
            .jit_call("ACTORS-T", &[Value::Int(n as i64)])
            .unwrap()
            .unwrap();
        let d2 = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!(
            "D2 whole loop NATIVE + typed host intrinsic (#430) {d2:>12.1} ns/iter   ({d2v:?})"
        );
        let t0 = Instant::now();
        let mut d3v = 0.0;
        for i in 0..n {
            d3v += actor_x(black_box(i as i64));
        }
        let d3 = t0.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!(
            "D3 pure Rust loop                                  {d3:>12.1} ns/iter   ({d3v:.1})"
        );
        println!(
            "   ratios vs Rust: interp+untyped {:.0}x, native+intrinsic {:.1}x\n",
            d1 / d3,
            d2 / d3
        );

        // --- C: array batch ---------------------------------------------------
        println!("C. dot product, 100,000 f64 (typed arrays, zero-copy membrane)");
        let m = 100_000usize;
        eval_str(
            "(progn (setq *a* (typed-array 100000 'float64)) \
                    (setq *b* (typed-array 100000 'float64)) \
                    (fill-t *a* *b* 100000))",
            &env,
        )
        .expect("typed-array setup failed");
        // Best of REPS: a single 100k pass is ~0.1-0.3 ms, short enough for
        // scheduler noise to dominate one sample.
        const REPS: usize = 30;
        let best = |f: &mut dyn FnMut()| {
            (0..REPS)
                .map(|_| {
                    let t0 = Instant::now();
                    f();
                    t0.elapsed().as_secs_f64() * 1e9 / m as f64
                })
                .fold(f64::INFINITY, f64::min)
        };
        let dot_form = reader::read("(dot-t *a* *b* 100000)", &env).unwrap();
        let fill_form = reader::read("(fill-t *a* *b* 100000)", &env).unwrap();
        let mut vd = LispVal::Nil;
        let c1 = best(&mut || vd = evaluator::eval(&dot_form, &env).unwrap());
        println!(
            "C1 defun* NATIVE dot over typed arrays             {c1:>12.2} ns/elem   ({})",
            lamedh::printer::print(&vd)
        );
        let c1f = best(&mut || {
            black_box(evaluator::eval(&fill_form, &env).unwrap());
        });
        println!("C1f defun* NATIVE fill of two typed arrays        {c1f:>12.2} ns/elem");

        let a: Vec<f64> = (0..m).map(|i| 0.5 * i as f64).collect();
        let b: Vec<f64> = vec![2.0; m];
        let mut dot = 0.0;
        let c2 = best(&mut || {
            dot = black_box(&a)
                .iter()
                .zip(black_box(&b))
                .map(|(x, y)| x * y)
                .sum::<f64>();
        });
        println!(
            "C2 pure Rust iterator dot                          {c2:>12.2} ns/elem   ({dot:.1})"
        );
        let mut ra = vec![0.0f64; m];
        let mut rb = vec![0.0f64; m];
        let c2f = best(&mut || {
            let (ra, rb) = (black_box(&mut ra), black_box(&mut rb));
            for i in 0..m {
                ra[i] = 0.5 * i as f64;
                rb[i] = 2.0;
            }
        });
        println!("C2f pure Rust fill of two arrays                   {c2f:>12.2} ns/elem");
        println!(
            "   ratios vs Rust: dot {:.1}x, fill {:.1}x",
            c1 / c2,
            c1f / c2f
        );

        println!("   ratio vs Rust: {:.1}x", c1 / c2);

        // float32 (#678): versioned loops and F32 Variables over packed arrays.
        eval_str(
            "(progn (setq *f* (typed-array 100000 'float32)) \
                    (setq *g* (typed-array 100000 'float32)) \
                    (fill32 *f* *g*))",
            &env,
        )
        .expect("float32 setup failed");
        let dot32_form = reader::read("(dot32 *f* *g*)", &env).unwrap();
        let fill32_form = reader::read("(fill32 *f* *g*)", &env).unwrap();
        let c3 = best(&mut || vd = evaluator::eval(&dot32_form, &env).unwrap());
        println!(
            "C3 NATIVE dot over float32 arrays                  {c3:>12.2} ns/elem   ({})",
            lamedh::printer::print(&vd)
        );
        let c3f = best(&mut || {
            black_box(evaluator::eval(&fill32_form, &env).unwrap());
        });
        println!("C3f NATIVE fill of two float32 arrays             {c3f:>12.2} ns/elem");
        let fa: Vec<f32> = (0..m).map(|i| 0.5 * i as f32).collect();
        let fb: Vec<f32> = vec![2.0; m];
        let mut dot32 = 0f32;
        let c4 = best(&mut || {
            let (a, b) = (black_box(&fa), black_box(&fb));
            let mut s = 0f32;
            for i in 0..m {
                s += a[i] * b[i];
            }
            dot32 = s;
        });
        println!(
            "C4 pure Rust sequential f32 dot                    {c4:>12.2} ns/elem   ({dot32:.1})"
        );
        println!(
            "   ratio vs Rust: dot32 {:.1}x\n",
            c3 / c4
        );

        // --- E: sealed bulk op ------------------------------------------------
        let threads = lamedh::jit::bulk_threads();
        println!(
            "E. sphere-SDF fill, 1,000,000 f64 (sealed bulk op, #437; {threads} pool thread(s))"
        );
        assert_eq!(
            lamedh::printer::print(&eval_str("(sealed-p 'sdf-at)", &env).unwrap()),
            "T",
            "SDF-AT must be a sealed kernel"
        );
        let nd = 1_000_000usize;
        let reps = 10u32;
        eval_str("(setq *d* (typed-array 1000000 'float64))", &env).unwrap();
        let fill_loop = reader::read("(sdf-fill-loop *d* 1000000)", &env).unwrap();
        let par_fill = reader::read("(par-fill! 'sdf-at *d*)", &env).unwrap();
        let per_elem = |form: &LispVal| {
            evaluator::eval(form, &env).unwrap();
            let t0 = Instant::now();
            for _ in 0..reps {
                evaluator::eval(form, &env).unwrap();
            }
            t0.elapsed().as_secs_f64() * 1e9 / (nd as f64 * reps as f64)
        };
        let d1 = per_elem(&fill_loop);
        let s1 = eval_str("(aref *d* 765432)", &env).unwrap();
        println!(
            "E1 NATIVE defun* fill loop, one thread (before)    {d1:>12.2} ns/elem   ({})",
            lamedh::printer::print(&s1)
        );
        let d2 = per_elem(&par_fill);
        let s2 = eval_str("(aref *d* 765432)", &env).unwrap();
        println!(
            "E2 par-fill! over sealed SDF-AT (after)            {d2:>12.2} ns/elem   ({})",
            lamedh::printer::print(&s2)
        );
        assert_eq!(s1, s2, "par-fill! must agree with the loop");
        // E2.5: the same sealed kernel driven from the host through the
        // embedding API into a reused buffer — no snapshot, no commit.
        let mut words = vec![0u64; nd];
        let mut d25 = 0.0;
        env.jit_with_sealed("SDF-AT", |k| {
            k.run_bulk(None, &mut words, None).unwrap();
            let t0 = Instant::now();
            for _ in 0..reps {
                k.run_bulk(None, &mut words, None).unwrap();
            }
            d25 = t0.elapsed().as_secs_f64() * 1e9 / (nd as f64 * reps as f64);
        })
        .expect("SDF-AT is sealed");
        println!(
            "E2.5 host run_bulk into a reused buffer             {d25:>12.2} ns/elem   ({})",
            f64::from_bits(words[765432])
        );
        let mut out = vec![0.0f64; nd];
        let t0 = Instant::now();
        for _ in 0..reps {
            for (i, o) in out.iter_mut().enumerate() {
                *o = rust_sd_sphere(black_box(0.000001 * i as f64), 0.5, 0.25);
            }
            black_box(&out);
        }
        let d3 = t0.elapsed().as_secs_f64() * 1e9 / (nd as f64 * reps as f64);
        println!(
            "E3 pure Rust fill loop, one thread                 {d3:>12.2} ns/elem   ({})",
            out[765432]
        );
        let t0 = Instant::now();
        for _ in 0..reps {
            use rayon::prelude::*;
            out.par_chunks_mut(nd.div_ceil(threads * 16))
                .enumerate()
                .for_each(|(ci, dst)| {
                    let base = ci * nd.div_ceil(threads * 16);
                    for (k, o) in dst.iter_mut().enumerate() {
                        *o = rust_sd_sphere(black_box(0.000001 * (base + k) as f64), 0.5, 0.25);
                    }
                });
            black_box(&out);
        }
        let d4 = t0.elapsed().as_secs_f64() * 1e9 / (nd as f64 * reps as f64);
        println!(
            "E4 pure Rust rayon fill, {threads} thread(s)                   {d4:>12.2} ns/elem   ({})",
            out[765432]
        );
        println!(
            "   speedup par-fill! vs loop: {:.1}x; vs Rust: loop {:.1}x of 1-thread, par-fill! {:.2}x of rayon",
            d1 / d2,
            d1 / d3,
            d2 / d4
        );

        // --- F: parallel meshing (#432) ---------------------------------------
        {
            let n = 256usize;
            let samples = (n * n * n) as f64;
            let threads = lamedh::jit::bulk_threads();
            println!(
                "\nF. parallel meshing, {n}^3 = {} samples of a two-sphere SDF, {threads} thread(s) (#432)",
                n * n * n
            );
            eval_all(F_DEFS, &env).unwrap();
            let handle = native_entry("F-SD", &env).expect("extract F-SD");
            let report = |label: &str, wall: f64, setup: f64, r: &[f64], base: f64| {
                let sum: f64 = r.iter().sum();
                println!(
                    "{label:<54} {:>8.1} ms  {:>6.2} ns/sample  setup {:>7.1} ms/worker  sum {sum:.6}",
                    wall * 1e3,
                    wall * 1e9 / samples,
                    setup * 1e3,
                );
                if base > 0.0 {
                    println!("{:<54} {:>8.2}x vs F1", "", base / wall);
                }
            };
            // F1: one thread, whole grid, Lisp slab function in this world.
            let t0 = Instant::now();
            let r1: Vec<f64> = (0..n)
                .map(
                    |k| match eval_str(&format!("(f-slab {k} {n})"), &env).unwrap() {
                        LispVal::Float(f) => f,
                        other => panic!("f-slab returned {other:?}"),
                    },
                )
                .collect();
            let w1 = t0.elapsed().as_secs_f64();
            report("F1 one thread, one world, Lisp slab fn", w1, 0.0, &r1, 0.0);
            let ref_sum: f64 = r1.iter().sum();

            // F2: the lisp-master pattern — N client threads, ONE interpreter
            // thread owning the only world; every slab is a mpsc round trip.
            let (jtx, jrx) = std::sync::mpsc::channel::<(usize, std::sync::mpsc::Sender<f64>)>();
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
            let master = std::thread::Builder::new()
                .stack_size(512 << 20)
                .spawn(move || {
                    let menv = Environment::with_stdlib();
                    eval_all(F_DEFS, &menv).unwrap();
                    ready_tx.send(()).unwrap();
                    while let Ok((k, reply)) = jrx.recv() {
                        let v = match eval_str(&format!("(f-slab {k} {n})"), &menv).unwrap() {
                            LispVal::Float(f) => f,
                            other => panic!("f-slab returned {other:?}"),
                        };
                        reply.send(v).unwrap();
                    }
                })
                .unwrap();
            ready_rx.recv().unwrap(); // master's world is built; setup excluded
            let jtx = std::sync::Mutex::new(jtx);
            let (w2, s2, r2) = par_run(threads, n, || {
                let tx = jtx.lock().unwrap().clone();
                move |k| {
                    let (rtx, rrx) = std::sync::mpsc::channel();
                    tx.send((k, rtx)).unwrap();
                    rrx.recv().unwrap()
                }
            });
            drop(jtx);
            master.join().unwrap();
            report(
                "F2 lisp-master: N clients -> 1 world (mpsc)",
                w2,
                s2,
                &r2,
                w1,
            );

            // F3: a world per worker thread. Each worker builds its own
            // Environment (with_stdlib: the thread's first call pays the real
            // stdlib load; every later call on that thread is a fork).
            let (w3, s3, r3) = par_run(threads, n, || {
                let wenv = Environment::with_stdlib();
                eval_all(F_DEFS, &wenv).unwrap();
                move |k| match eval_str(&format!("(f-slab {k} {n})"), &wenv).unwrap() {
                    LispVal::Float(f) => f,
                    other => panic!("f-slab returned {other:?}"),
                }
            });
            report("F3 world per worker thread, Lisp slab fn", w3, s3, &r3, w1);
            // The cost of getting a world: first call on a thread vs a fork.
            let f3_fork = {
                let t = Instant::now();
                let h = std::thread::Builder::new()
                    .stack_size(512 << 20)
                    .spawn(|| {
                        let _first = Environment::with_stdlib();
                        let t = Instant::now();
                        let _second = Environment::with_stdlib();
                        t.elapsed().as_secs_f64()
                    })
                    .unwrap();
                let second = h.join().unwrap();
                (t.elapsed().as_secs_f64(), second)
            };
            println!(
                "   fresh thread: first with_stdlib() + second = {:.1} ms total; the second (a fork) = {:.2} ms",
                f3_fork.0 * 1e3,
                f3_fork.1 * 1e3
            );

            // F4: ONE world on the main thread, a Send+Sync NativeFnHandle
            // cloned into every worker; workers run the sample loop in Rust.
            let (w4, s4, r4) = par_run(threads, n, || {
                let h = handle.clone();
                move |k| {
                    let (mut acc, z) = (0.0, f_coord(k, n));
                    for j in 0..n {
                        let y = f_coord(j, n);
                        for i in 0..n {
                            acc += h.call_f3(f_coord(i, n), y, z);
                        }
                    }
                    acc
                }
            });
            report(
                "F4 shared NativeFnHandle, per-sample call_f3",
                w4,
                s4,
                &r4,
                w1,
            );

            // F5: pure Rust on the same threads.
            let (w5, s5, r5) = par_run(threads, n, || move |k| rust_slab(k, n));
            report("F5 pure Rust, same threads", w5, s5, &r5, w1);
            for (name, r) in [("F2", &r2), ("F3", &r3)] {
                let sum: f64 = r.iter().sum();
                assert!(
                    (sum - ref_sum).abs() <= 1e-9 * ref_sum.abs().max(1.0),
                    "{name} disagrees"
                );
            }
            let s4sum: f64 = r4.iter().sum();
            let s5sum: f64 = r5.iter().sum();
            assert!(
                (s4sum - s5sum).abs() <= 1e-9 * s5sum.abs().max(1.0),
                "F4 vs Rust disagree"
            );
        }
    });
}
