use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=assets/TraceDesk.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-env-changed=RC_EXE");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return;
    }
    println!("cargo:rustc-link-arg-bin=TraceDesk-Rust=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bin=TraceDesk-Rust=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'"
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("TraceDesk.res");
    let rc = env::var_os("RC_EXE")
        .map(PathBuf::from)
        .or_else(|| {
            let dir = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
            std::fs::read_dir(dir)
                .ok()?
                .flatten()
                .map(|f| f.path().join("x64/rc.exe"))
                .filter(|f| f.is_file())
                .max()
        })
        .unwrap_or_else(|| "rc.exe".into());
    assert!(
        Command::new(rc)
            .current_dir("assets")
            .arg("/nologo")
            .arg("/fo")
            .arg(&out)
            .arg("app.rc")
            .status()
            .expect("Windows SDK rc.exe required")
            .success()
    );
    println!("cargo:rustc-link-arg={}", out.display());
}
