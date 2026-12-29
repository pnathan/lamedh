//! The game, independent of the platform: one Lamedh world, the arrays the
//! Lisp code updates in place, and handles to the per-frame functions. The
//! native binary (`src/bin/native.rs`) and the web bindings (`src/web.rs`)
//! both drive this.

use lamedh::convert::ArgsExt;
use lamedh::environment::Environment;
use lamedh::{ElemTy, FnHandle, LispError, LispVal, Shared, TypedArrayObj, eval_all, fn_handle};

/// The game's Lisp, compiled into the binary.
pub const GAME_LISP: &str = include_str!("../lisp/game.lisp");
/// Untyped twins of the typed kernels, for the typed-vs-untyped measurement.
const UNTYPED_LISP: &str = include_str!("../lisp/untyped.lisp");

/// Extra Lisp used only by the measurements.
const BENCH_LISP: &str = "
(defun host-loop (k)
  (let ((s 0.0)) (dotimes (i k) (setq s (+ s (host-noise (float i))))) s))
(defun-typed (host-loop-typed float64) ((k int64))
  (let ((s 0.0)) (dotimes (i k) (setq s (+ s (host-noise-typed (float i))))) s))";

/// A float32 array owned jointly by the host and the Lisp world.
fn f32_array(n: usize) -> Shared<TypedArrayObj> {
    Shared::new(TypedArrayObj::new(ElemTy::Float32, n))
}

/// `host-noise` as a typed host intrinsic: a plain `extern "C"` function
/// typed code calls without boxing (natively, from machine code).
extern "C" fn noise_typed(x: f64) -> f64 {
    noise(x)
}

/// Cheap deterministic noise in [-0.5, 0.5): the host builtin `host-noise`.
pub fn noise(x: f64) -> f64 {
    let v = (x * 12.9898).sin() * 43758.5453;
    v - v.floor() - 0.5
}

pub struct Game {
    pub env: Shared<Environment>,
    pub px: Shared<TypedArrayObj>,
    pub py: Shared<TypedArrayObj>,
    pub vx: Shared<TypedArrayObj>,
    pub vy: Shared<TypedArrayObj>,
    pub angles: Shared<TypedArrayObj>,
    pub lens: Shared<TypedArrayObj>,
    pub parents: Shared<TypedArrayObj>,
    pub local: Shared<TypedArrayObj>,
    pub world: Shared<TypedArrayObj>,
    particles_step: FnHandle,
    pose_skeleton: FnHandle,
    particles_step_untyped: FnHandle,
    pose_skeleton_untyped: FnHandle,
    tick: FnHandle,
    nop: FnHandle,
    host_loop: FnHandle,
    host_loop_typed: FnHandle,
    pub frame: i64,
}

impl Game {
    /// Load the standard library and the game script, register the host
    /// builtin, and build the shared arrays.
    pub fn new(particles: usize, bones: usize, npcs: usize) -> Result<Game, LispError> {
        // One world per process (or per wasm instance): `_fresh` skips the
        // per-thread prototype cache, which only pays off for a second world.
        let env = Environment::with_stdlib_fresh();

        // A host builtin: Lisp calls it like any function. Arguments arrive
        // as `LispVal`s; `ArgsExt::parse` converts and reports bad ones.
        env.register_fn("HOST-NOISE", |args, _env| {
            let (x,): (f64,) = args.parse("HOST-NOISE")?;
            Ok(LispVal::Float(noise(x)))
        });

        // The same function as a typed host intrinsic: typed Lisp calls it
        // with raw f64s. Must be registered before the typed code using it.
        env.register_typed_host_fn("HOST-NOISE-TYPED", noise_typed as extern "C" fn(f64) -> f64);

        eval_all(GAME_LISP, &env)?;
        eval_all(BENCH_LISP, &env)?;
        eval_all(UNTYPED_LISP, &env)?;
        eval_all(&format!("(setq *npcs* (spawn-npcs {npcs}))"), &env)?;

        let (px, py, vx, vy) = (
            f32_array(particles),
            f32_array(particles),
            f32_array(particles),
            f32_array(particles),
        );
        // Initial state: written through zero-copy `&mut [f32]` views.
        px.with_f32_slice_mut(|xs| {
            xs.iter_mut()
                .enumerate()
                .for_each(|(i, x)| *x = i as f32 * 0.01)
        });
        py.with_f32_slice_mut(|ys| {
            ys.iter_mut()
                .enumerate()
                .for_each(|(i, y)| *y = 1.0 + (i % 7) as f32)
        });
        vx.with_f32_slice_mut(|vs| {
            vs.iter_mut()
                .enumerate()
                .for_each(|(i, v)| *v = noise(i as f64) as f32)
        });

        let angles = f32_array(bones);
        let lens = f32_array(bones);
        lens.with_f32_slice_mut(|ls| ls.fill(1.0));
        let parents = Shared::new(TypedArrayObj::new(ElemTy::Int64, bones));
        for b in 0..bones {
            // A chain: bone b hangs off bone b - 1; bone 0 is the root.
            parents
                .set(b, &LispVal::Number(b as i64 - 1))
                .map_err(LispError::Generic)?;
        }

        Ok(Game {
            particles_step: fn_handle("particles-step!", &env)?,
            pose_skeleton: fn_handle("pose-skeleton!", &env)?,
            particles_step_untyped: fn_handle("particles-step-untyped!", &env)?,
            pose_skeleton_untyped: fn_handle("pose-skeleton-untyped!", &env)?,
            tick: fn_handle("tick", &env)?,
            nop: fn_handle("nop", &env)?,
            host_loop: fn_handle("host-loop", &env)?,
            host_loop_typed: fn_handle("host-loop-typed", &env)?,
            env,
            px,
            py,
            vx,
            vy,
            angles,
            lens,
            parents,
            local: f32_array(16),
            world: f32_array(16 * bones),
            frame: 0,
        })
    }

    pub fn step_particles(&self, dt: f32) -> Result<LispVal, LispError> {
        self.particles_with(&self.particles_step, dt)
    }

    /// The same particle step, run by the untyped twin (interpreter).
    pub fn step_particles_untyped(&self, dt: f32) -> Result<LispVal, LispError> {
        self.particles_with(&self.particles_step_untyped, dt)
    }

    fn particles_with(&self, f: &FnHandle, dt: f32) -> Result<LispVal, LispError> {
        let a = |x: &Shared<TypedArrayObj>| LispVal::TypedArray(x.clone());
        f.call(
            &[
                a(&self.px),
                a(&self.py),
                a(&self.vx),
                a(&self.vy),
                LispVal::Float32(dt),
            ],
            &self.env,
        )
    }

    pub fn pose_skeleton(&self, t: f32) -> Result<LispVal, LispError> {
        self.skeleton_with(&self.pose_skeleton, t)
    }

    /// The same skeleton pose, run by the untyped twin (interpreter).
    pub fn pose_skeleton_untyped(&self, t: f32) -> Result<LispVal, LispError> {
        self.skeleton_with(&self.pose_skeleton_untyped, t)
    }

    fn skeleton_with(&self, f: &FnHandle, t: f32) -> Result<LispVal, LispError> {
        // Animate: each bone swings with a phase offset. Written in place.
        self.angles.with_f32_slice_mut(|xs| {
            for (b, a) in xs.iter_mut().enumerate() {
                *a = 0.3 * (t + b as f32 * 0.5).sin();
            }
        });
        let a = |x: &Shared<TypedArrayObj>| LispVal::TypedArray(x.clone());
        f.call(
            &[
                a(&self.angles),
                a(&self.lens),
                a(&self.parents),
                a(&self.local),
                a(&self.world),
            ],
            &self.env,
        )
    }

    pub fn think(&mut self) -> Result<LispVal, LispError> {
        self.frame += 1;
        self.tick.call(&[LispVal::Number(self.frame)], &self.env)
    }

    /// One whole frame: game logic, skeleton, particles.
    pub fn frame(&mut self, dt: f32) -> Result<(), LispError> {
        self.think()?;
        self.pose_skeleton(self.frame as f32 * dt)?;
        self.step_particles(dt)?;
        Ok(())
    }

    /// A checksum over everything the frames wrote, to compare builds.
    pub fn checksum(&self) -> f64 {
        let sum = |a: &Shared<TypedArrayObj>| {
            a.with_f32_slice(|xs| xs.iter().map(|&x| x as f64).sum::<f64>())
                .unwrap_or(0.0)
        };
        let npcs = lamedh::call_function("npc-checksum", &[self.npcs()], &self.env)
            .ok()
            .and_then(|v| v.as_float().ok())
            .unwrap_or(f64::NAN);
        sum(&self.px) + sum(&self.py) + sum(&self.world) + npcs
    }

    fn npcs(&self) -> LispVal {
        self.env.get("*NPCS*").unwrap_or(LispVal::Nil)
    }

    // ---- boundary measurements --------------------------------------------

    /// `k` host -> Lisp calls of a trivial function through a `FnHandle`.
    pub fn call_nop(&self, k: u32) -> Result<(), LispError> {
        for i in 0..k {
            self.nop.call(&[LispVal::Number(i as i64)], &self.env)?;
        }
        Ok(())
    }

    /// `k` host -> Lisp calls of the same function through `eval_str`.
    pub fn eval_nop(&self, k: u32) -> Result<(), LispError> {
        for i in 0..k {
            lamedh::eval_str(&format!("(nop {i})"), &self.env)?;
        }
        Ok(())
    }

    /// One host -> Lisp call that makes `k` Lisp -> host calls.
    pub fn lisp_calls_host(&self, k: u32) -> Result<(), LispError> {
        self.host_loop
            .call(&[LispVal::Number(k as i64)], &self.env)?;
        Ok(())
    }

    /// As `lisp_calls_host`, from typed code to the typed intrinsic.
    pub fn typed_lisp_calls_host(&self, k: u32) -> Result<(), LispError> {
        self.host_loop_typed
            .call(&[LispVal::Number(k as i64)], &self.env)?;
        Ok(())
    }
}
