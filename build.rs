use std::{env, path::PathBuf, process::Command};

fn main() {
    // The debug ribbon keeps larger widget values on the native UI thread's stack.
    if env::var("PROFILE").as_deref() == Ok("debug")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=wxele=/STACK:16777216");
    }
    let guest = "src/ui_guest.rs";
    println!("cargo:rerun-if-changed={guest}");
    println!("cargo:rerun-if-changed=src/ui_abi.rs");
    println!("cargo:rerun-if-changed=src/ui_icon.rs");
    println!("cargo:rerun-if-changed=src/output_number.rs");
    let output =
        PathBuf::from(env::var_os("OUT_DIR").expect("Cargo build directory")).join("wxele-ui.wasm");
    let status = Command::new(env::var_os("RUSTC").expect("Cargo Rust compiler"))
        .args([
            guest,
            "--edition=2024",
            "--crate-type=cdylib",
            "--target=wasm32v1-none",
            "-Copt-level=s",
            "-Cpanic=abort",
            "-Cstrip=symbols",
            "-o",
        ])
        .arg(output)
        .status()
        .expect("start the Rust compiler for the UI module");
    assert!(
        status.success(),
        "UI build failed. Install the target with rustup target add wasm32v1-none"
    );
}
