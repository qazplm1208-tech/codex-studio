#[path = "../windows-brand.rs"]
mod brand;
fn main() {
    for key in [
        "STUDIO_BUILD_VERSION",
        "STUDIO_PAYLOAD_SHA256",
        "STUDIO_HOST_SHA256",
    ] {
        println!("cargo:rerun-if-env-changed={key}")
    }
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("installer.manifest");
    println!("cargo:rerun-if-changed=installer.manifest");
    println!("cargo:rustc-link-arg-bin=StudioInstaller=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bin=StudioInstaller=/MANIFESTINPUT:{}",
        manifest.display()
    );
    brand::windows_exe(
        "StudioInstaller",
        "Codex Studio 安装向导",
        "Codex-Studio-Setup",
        env!("CARGO_PKG_VERSION"),
    );
}
