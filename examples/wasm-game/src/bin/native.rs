//! The game natively, with the same measurements the web build makes
//! (`js/bench.mjs`), so the tiers compare on one machine.
//!
//!   cargo run --release --bin native                  # interpreter + closure tier
//!   cargo run --release --bin native --features jit   # + Cranelift native tier

use std::time::Instant;
use wasm_game::game::Game;

/// Same sizes as js/bench.mjs.
const PARTICLES: usize = 10_000;
const BONES: usize = 64;
const NPCS: usize = 500;
const FRAMES: u32 = 60;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The interpreter recurses on the native stack; give it the large stack
    // the library documents. (A web build cannot, and keeps lower limits.)
    lamedh::with_large_stack(|| run().map_err(|e| e.to_string()))?;
    Ok(())
}

fn run() -> Result<(), lamedh::LispError> {
    let tier = if cfg!(feature = "jit") {
        "native-jit"
    } else {
        "native-nojit"
    };
    let t = Instant::now();
    let mut g = Game::new(PARTICLES, BONES, NPCS)?;
    println!("{tier} startup_ms {:.1}", ms(t));

    // Warm up (first calls compile/elaborate typed code).
    for _ in 0..5 {
        g.frame(1.0 / 60.0)?;
    }
    let per_frame = |label: &str, f: &mut dyn FnMut() -> Result<(), lamedh::LispError>| {
        let t = Instant::now();
        for _ in 0..FRAMES {
            f()?;
        }
        println!("{tier} {label}_ms {:.3}", ms(t) / FRAMES as f64);
        Ok::<(), lamedh::LispError>(())
    };
    let dt = 1.0f32 / 60.0;
    per_frame("think_500_npcs", &mut || g.think().map(drop))?;
    per_frame("skeleton_64_bones", &mut || g.pose_skeleton(1.0).map(drop))?;
    per_frame("particles_10k", &mut || g.step_particles(dt).map(drop))?;
    per_frame("skeleton_64_bones_untyped", &mut || {
        g.pose_skeleton_untyped(1.0).map(drop)
    })?;
    per_frame("particles_10k_untyped", &mut || {
        g.step_particles_untyped(dt).map(drop)
    })?;

    let per_call = |label: &str, k: u32, f: &dyn Fn(u32) -> Result<(), lamedh::LispError>| {
        let t = Instant::now();
        f(k)?;
        println!("{tier} {label}_ns {:.0}", ms(t) * 1e6 / k as f64);
        Ok::<(), lamedh::LispError>(())
    };
    per_call("host_to_lisp_fnhandle", 100_000, &|k| g.call_nop(k))?;
    per_call("host_to_lisp_eval_str", 10_000, &|k| g.eval_nop(k))?;
    per_call("lisp_to_host_builtin", 100_000, &|k| g.lisp_calls_host(k))?;
    per_call("typed_lisp_to_host_intrinsic", 100_000, &|k| {
        g.typed_lisp_calls_host(k)
    })?;

    // Determinism check across builds: fresh game, fixed frames.
    let mut g = Game::new(PARTICLES, BONES, NPCS)?;
    for _ in 0..FRAMES {
        g.frame(dt)?;
    }
    println!("{tier} checksum {:.6}", g.checksum());
    Ok(())
}
