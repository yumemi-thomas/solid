//! The harness links the compiler's napi layer but never calls into Node, so the N-API symbols
//! may stay undefined. Release builds strip the references; debug builds need the linker told.
fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match os.as_str() {
        "macos" | "ios" => println!("cargo:rustc-link-arg=-Wl,-undefined,dynamic_lookup"),
        "linux" => println!("cargo:rustc-link-arg=-Wl,--unresolved-symbols=ignore-all"),
        _ => {}
    }
}
