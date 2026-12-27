#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Studio 的 Rust 首选窗口。保留原版和早期 Rust 入口，使用同一套本地应用服务。
mod app;
mod bridge;
mod icons;
mod jobs;
mod legacy;
mod markdown;
mod native;
mod panels;
mod protocol;
#[cfg(test)]
mod tests;
mod timeline;
mod view;
mod voice;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, ViewportBuilder};
use std::path::PathBuf;
use std::sync::Arc;

fn fonts(ctx: &egui::Context) {
    let mut family = FontDefinitions::default();
    let Some(system) = std::env::var_os("SystemRoot").map(PathBuf::from) else {
        return;
    };
    let dir = system.join("Fonts");
    for file in [
        "msyh.ttc",
        "msyh.ttf",
        "simhei.ttf",
        "simsun.ttc",
        "Deng.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            family
                .font_data
                .insert("studio-cn".into(), Arc::new(FontData::from_owned(bytes)));
            for key in [FontFamily::Proportional, FontFamily::Monospace] {
                let names = family.families.entry(key).or_default();
                names.push("studio-cn".into());
            }
            break;
        }
    }
    let mut bold = family
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Ok(bytes) = std::fs::read(dir.join("msyhbd.ttc")) {
        family
            .font_data
            .insert("studio-bold".into(), Arc::new(FontData::from_owned(bytes)));
        bold.insert(0, "studio-bold".into());
    }
    family
        .families
        .insert(FontFamily::Name("studio-bold".into()), bold);
    ctx.set_fonts(family);
}
fn fatal(text: &str) {
    let s: Vec<_> = text.encode_utf16().chain([0]).collect();
    let title: Vec<_> = "Codex Studio".encode_utf16().chain([0]).collect();
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            std::ptr::null_mut(),
            s.as_ptr(),
            title.as_ptr(),
            0x10,
        );
    }
}
static UI_WAKE: std::sync::OnceLock<native::api::Wake> = std::sync::OnceLock::new();
fn native_wake() {
    if let Some(w) = UI_WAKE.get() {
        w.notify()
    }
}
fn main() {
    let startup = std::time::Instant::now();
    let paths = match protocol::Paths::detect() {
        Ok(p) => p,
        Err(e) => {
            fatal(e);
            return;
        }
    };
    let id = std::env::args().skip(1).find_map(|s| {
        s.strip_prefix("--studio-thread=")
            .filter(|id| protocol::valid(id))
            .map(str::to_owned)
    });
    if !std::env::args().any(|a| a == "--classic") {
        let result =
            bridge::Host::new(paths, id, startup).and_then(|host| native::run(Box::new(host)));
        if let Err(e) = result {
            fatal(&format!(
                "Rust 界面启动失败：{e}。可从开始菜单打开原版界面。"
            ));
        }
        return;
    }
    let native = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("Codex Studio")
            .with_app_id("Local.CodexStudio.v01774")
            .with_inner_size([1360., 892.])
            .with_min_inner_size([800., 560.])
            .with_decorations(false)
            .with_icon(icons::app_icon()),
        renderer: eframe::Renderer::Glow,
        vsync: true,
        ..Default::default()
    };
    let run = eframe::run_native(
        "Codex Studio",
        native,
        Box::new(move |cc| {
            fonts(&cc.egui_ctx);
            view::styles(&cc.egui_ctx);
            Ok(Box::new(app::Studio::new(cc.egui_ctx.clone(), paths, id)))
        }),
    );
    if run.is_err() {
        fatal("备用图形窗口启动失败。请核对显示驱动或使用原版窗口。");
    }
}
