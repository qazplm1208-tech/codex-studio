//! Windows 原生窗口：不使用 WebView、Chromium、远程调试或桌面截图。
pub mod api;
mod history;
mod icons;
mod paint;
mod render;
mod state;
#[cfg(test)]
mod tests;
mod window;
pub use window::run;
#[allow(unused_imports)]
pub use window::run_locale;
