#[path = "../windows-brand.rs"]
mod brand;
fn main() {
    brand::windows_exe(
        "StudioArchive",
        "Codex Studio 本地归档",
        "StudioArchive",
        env!("CARGO_PKG_VERSION"),
    );
}
