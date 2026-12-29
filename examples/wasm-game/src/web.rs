//! `wasm-bindgen` bindings: what a web build of the game exports to JS.
//!
//! Lamedh runs on the thread that calls in, and every call returns before
//! the next frame, so the browser stays responsive between frames. A trap
//! (see docs/wasm.md) leaves the instance unusable: JS must drop it and
//! instantiate the module again.

use crate::game::Game;
use js_sys::{Float32Array, Function};
use wasm_bindgen::prelude::*;

fn js_err(e: lamedh::LispError) -> JsError {
    JsError::new(&e.to_string())
}

#[wasm_bindgen]
pub struct WebGame(Game);

// ---- build-time snapshot (wizer) -------------------------------------------
//
// Loading the standard library is most of startup. `wizer --init-func
// wizer_init` runs this at build time and writes the initialized memory into
// the module, so `WebGame::from_snapshot()` starts with the world already
// loaded. See docs/web-game.md ("Startup").

/// The sizes the snapshot is built with.
pub const SNAPSHOT_SIZES: (usize, usize, usize) = (4000, 24, 200);

thread_local! {
    static SNAPSHOT: std::cell::RefCell<Option<Game>> = const { std::cell::RefCell::new(None) };
}

/// Build-time initializer for wizer: builds the game into memory. It must
/// not call any import, and building a `Game` calls none.
#[unsafe(no_mangle)]
pub extern "C" fn wizer_init() {
    let (p, b, n) = SNAPSHOT_SIZES;
    let game = Game::new(p, b, n).expect("game loads");
    SNAPSHOT.with(|s| *s.borrow_mut() = Some(game));
}

#[wasm_bindgen]
impl WebGame {
    /// Load the standard library and the game. The slow call: do it once.
    #[wasm_bindgen(constructor)]
    pub fn new(particles: usize, bones: usize, npcs: usize) -> Result<WebGame, JsError> {
        Game::new(particles, bones, npcs)
            .map(WebGame)
            .map_err(js_err)
    }

    /// The game `wizer_init` built at build time, if this module was
    /// snapshotted; otherwise build it now (the slow path). Either way the
    /// sizes are `SNAPSHOT_SIZES`. A snapshot can be taken only once.
    pub fn from_snapshot() -> Result<WebGame, JsError> {
        match SNAPSHOT.with(|s| s.borrow_mut().take()) {
            Some(g) => Ok(WebGame(g)),
            None => {
                let (p, b, n) = SNAPSHOT_SIZES;
                WebGame::new(p, b, n)
            }
        }
    }

    /// True if this module was snapshotted and the snapshot is still unused.
    pub fn has_snapshot() -> bool {
        SNAPSHOT.with(|s| s.borrow().is_some())
    }

    /// One whole frame: game logic, skeleton, particles.
    pub fn frame(&mut self, dt: f32) -> Result<(), JsError> {
        self.0.frame(dt).map_err(js_err)
    }

    pub fn think(&mut self) -> Result<(), JsError> {
        self.0.think().map(drop).map_err(js_err)
    }

    pub fn pose_skeleton(&self, t: f32) -> Result<(), JsError> {
        self.0.pose_skeleton(t).map(drop).map_err(js_err)
    }

    pub fn step_particles(&self, dt: f32) -> Result<(), JsError> {
        self.0.step_particles(dt).map(drop).map_err(js_err)
    }

    pub fn pose_skeleton_untyped(&self, t: f32) -> Result<(), JsError> {
        self.0.pose_skeleton_untyped(t).map(drop).map_err(js_err)
    }

    pub fn step_particles_untyped(&self, dt: f32) -> Result<(), JsError> {
        self.0.step_particles_untyped(dt).map(drop).map_err(js_err)
    }

    pub fn checksum(&self) -> f64 {
        self.0.checksum()
    }

    /// Call `f(xs, ys)` with the particle positions as `Float32Array` views
    /// straight into wasm memory: no copy. The views are valid only during
    /// the call (any allocation can move wasm memory), so `f` must use them
    /// at once, e.g. `gl.bufferSubData(...)`, or copy them.
    pub fn with_positions(&self, f: &Function) -> Result<(), JsValue> {
        let g = &self.0;
        g.px.with_f32_slice(|xs| {
            g.py.with_f32_slice(|ys| {
                // SAFETY: the views do not outlive this call, and nothing
                // allocates in wasm memory while `f` runs.
                let (xs, ys) = unsafe { (Float32Array::view(xs), Float32Array::view(ys)) };
                f.call2(&JsValue::NULL, &xs, &ys)
            })
        })
        .flatten()
        .unwrap_or(Ok(JsValue::NULL))
        .map(drop)
    }

    /// Call `f(m)` with every bone's world matrix (column-major 4x4, 16 floats
    /// per bone) as a zero-copy `Float32Array` view. Same rules as
    /// `with_positions`.
    pub fn with_bone_matrices(&self, f: &Function) -> Result<(), JsValue> {
        self.0
            .world
            .with_f32_slice(|m| {
                // SAFETY: as in `with_positions`.
                let m = unsafe { Float32Array::view(m) };
                f.call1(&JsValue::NULL, &m)
            })
            .unwrap_or(Ok(JsValue::NULL))
            .map(drop)
    }

    // ---- boundary measurements --------------------------------------------

    pub fn call_nop(&self, k: u32) -> Result<(), JsError> {
        self.0.call_nop(k).map_err(js_err)
    }

    pub fn eval_nop(&self, k: u32) -> Result<(), JsError> {
        self.0.eval_nop(k).map_err(js_err)
    }

    pub fn lisp_calls_host(&self, k: u32) -> Result<(), JsError> {
        self.0.lisp_calls_host(k).map_err(js_err)
    }

    pub fn typed_lisp_calls_host(&self, k: u32) -> Result<(), JsError> {
        self.0.typed_lisp_calls_host(k).map_err(js_err)
    }
}
