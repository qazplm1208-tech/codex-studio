#[path = "../windows-brand.rs"]
mod brand;
fn main() {
    brand::windows_exe(
        "StudioDesktop",
        "Codex Studio 备用窗口",
        "StudioDesktop",
        env!("CARGO_PKG_VERSION"),
    );
}
