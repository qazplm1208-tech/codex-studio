#[path = "../windows-brand.rs"]
mod brand;
use std::path::Path;

fn main() {
    brand::windows_exe(
        "StudioSetup",
        "Codex Studio 安装与维护",
        "StudioSetup",
        env!("CARGO_PKG_VERSION"),
    );
    for key in ["STUDIO_BUILD_VERSION", "STUDIO_PAYLOAD_SHA256"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("setup.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    if cfg!(target_os = "windows") {
        println!("cargo:rustc-link-arg-bin=StudioSetup=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=StudioSetup=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
