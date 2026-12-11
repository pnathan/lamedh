//! With the `wasm-tier` feature (#672), export the function table and let the
//! host grow it, so it can append the functions of modules emitted at run time.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_WASM_TIER").is_some() {
        println!("cargo:rustc-link-arg=--export-table");
        println!("cargo:rustc-link-arg=--growable-table");
    }
}
