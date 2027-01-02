use std::{env, path::PathBuf, process::Command};

fn main() {
    // The text is read while compiling, which cargo cannot see.
    println!("cargo:rerun-if-changed=locales");
    println!("cargo:rerun-if-changed=docs");
    // German is optional, so a release never waits for it: without its file, the app carries the English one.
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let notes = format!("docs/releases/v{}", env::var("CARGO_PKG_VERSION").unwrap());
    for (name, page) in [("GERMAN_NOTES", notes.as_str()), ("GERMAN_REPORTS", "docs/error-reports")] {
        let german = root.join(format!("{page}.de.md"));
        let path = if german.exists() { german } else { root.join(format!("{page}.md")) };
        println!("cargo:rustc-env={name}={}", path.display());
    }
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
