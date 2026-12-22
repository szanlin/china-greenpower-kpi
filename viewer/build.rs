use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/viewer.rc");
    println!("cargo:rerun-if-changed=assets/app-icon.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let assets = manifest_dir.join("assets");
    let rc = assets.join("viewer.rc");
    let res = out_dir.join("viewer-res.o");

    let windres = ["x86_64-w64-mingw32-windres", "windres"]
        .into_iter()
        .find(|candidate| {
            Command::new(candidate)
                .arg("--version")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
        })
        .expect("windres not found; install mingw-w64 (x86_64-w64-mingw32-windres)");

    let status = Command::new(windres)
        .arg("--input")
        .arg(&rc)
        .arg("--output")
        .arg(&res)
        .arg("--output-format=coff")
        .arg("--include-dir")
        .arg(&assets)
        .status()
        .expect("failed to run windres");
    assert!(status.success(), "windres failed for {}", rc.display());

    println!("cargo:rustc-link-arg-bins={}", res.display());
}
