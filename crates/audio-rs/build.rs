#[path = "../windows-brand.rs"]
mod brand;
fn main() {
    brand::windows_exe(
        "StudioVoice",
        "Codex Studio 听写",
        "StudioVoice",
        env!("CARGO_PKG_VERSION"),
    );
}
