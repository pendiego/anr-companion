use std::{env, path::PathBuf, process::Command};

fn main() {
    // The text is read while compiling, which cargo cannot see.
    println!("cargo:rerun-if-changed=locales");
    println!("cargo:rerun-if-changed=assets/impulso.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return;
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    let compiler = if cfg!(windows) { "rc.exe" } else { "llvm-rc" };
    let status = Command::new(compiler)
        .arg("/fo")
        .arg(&output)
        .arg("assets/app.rc")
        .status()
        .expect("Windows resource compiler required");
    assert!(status.success(), "failed to embed application icon");
    println!("cargo:rustc-link-arg-bin=anr-companion={}", output.display());
}
