//! The harness links the compiler's napi layer but never calls into Node, so the N-API symbols
//! may stay undefined (as in `solid_diff`'s build script).
fn main() {
    if std::env::var_os("CARGO_FEATURE_HARNESS").is_none() {
        return;
    }
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match os.as_str() {
        "macos" | "ios" => println!("cargo:rustc-link-arg=-Wl,-undefined,dynamic_lookup"),
        "linux" => println!("cargo:rustc-link-arg=-Wl,--unresolved-symbols=ignore-all"),
        _ => {}
    }
}
