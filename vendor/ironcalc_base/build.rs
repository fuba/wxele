fn main() {
    // This vendored release is built without its upstream Git checkout.
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rustc-env=GIT_VERSION={}", env!("CARGO_PKG_VERSION"));
}
