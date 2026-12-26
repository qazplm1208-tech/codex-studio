#[path = "../windows-brand.rs"]
mod brand;
fn main() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("launcher.manifest");
    println!("cargo:rerun-if-changed=launcher.manifest");
    println!("cargo:rustc-link-arg-bin=StudioLauncher=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bin=StudioLauncher=/MANIFESTINPUT:{}",
        manifest.display()
    );
    let version = env!("CARGO_PKG_VERSION");
    brand::windows_exe(
        "StudioLauncher",
        "Codex Studio 桌面启动器",
        "Codex Studio",
        version,
    );
    brand::windows_exe(
        "StudioRuntime",
        "Codex Studio 本地服务",
        "StudioRuntime",
        version,
    );
}
