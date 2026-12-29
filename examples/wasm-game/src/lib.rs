//! Embedding Lamedh in a Rust game that ships natively and on the web (#620).
//! The guide is `docs/web-game.md`.
//!
//! - [`game`]: the platform-independent part (one Lisp world, shared arrays,
//!   per-frame calls).
//! - `web` (wasm32 only): `wasm-bindgen` bindings for a browser or node.
//! - `src/bin/native.rs`: the same game and measurements as a native binary.

pub mod game;

#[cfg(target_arch = "wasm32")]
mod web;
