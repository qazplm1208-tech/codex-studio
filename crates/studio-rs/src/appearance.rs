//! 本机可选浅色外观。界面没有接收路径的参数，只有系统单选框能指定图片。
//! 缓存与安装路径相绑定，配置中只保存随机编号，不写入共享会话、备份正文或原始图片。
use crate::{
    App, Res, V, atomic, digest, guard, hex_id, id, json, mkdir, normalized, plain, revisions,
    settings, small,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{fs, path::PathBuf};
use studio_archive::crypto::VaultKey;
mod picture;
#[cfg(test)]
mod tests;

const MARKER: &str = "studioWallpaper";
const GLASS: &str = "studioGlass";
const DEFAULT_TRANSPARENCY: u64 = 42;
const DEFAULT_BLUR: u64 = 13;
const UNAVAILABLE: &str = "未找到可用的本机背景。请先选择一张图片。";
const WRITE: &str = "无法保存本机显示图，仍保留原有外观。";
const CHOOSE: &str = "请选择有效的背景操作。";

fn folder(ctx: &App) -> PathBuf {
    ctx.store
        .join("appearance-v1")
        .join(&digest(normalized(&ctx.root))[..24])
}
fn token(all: &V) -> Option<&str> {
    all.get(MARKER)?.as_str().filter(|id| hex_id(id, 32, 32))
}
fn cache(ctx: &App, all: &V) -> Option<PathBuf> {
    let dir = folder(ctx);
    let file = dir.join(format!("{}.bin", token(all)?));
    guard(&dir).ok()?;
    (plain(&file) && plain(&dir.join("archive.key"))).then_some(file)
}
pub(crate) fn available(ctx: &App, all: &V) -> bool {
    cache(ctx, all).is_some()
}

fn read(ctx: &App, all: &V) -> Res<Vec<u8>> {
    let name = token(all).ok_or(UNAVAILABLE)?;
    let file = cache(ctx, all).ok_or(UNAVAILABLE)?;
    let sealed = small(&file, (picture::DISPLAY_LIMIT + 65536) as u64).map_err(|_| UNAVAILABLE)?;
    let key = VaultKey::open_backup(&folder(ctx), false).map_err(|_| UNAVAILABLE)?;
    let photo = key
        .unseal_backup(
            &sealed,
            &format!("wallpaper/{name}"),
            picture::DISPLAY_LIMIT,
        )
        .map_err(|_| UNAVAILABLE)?;
    picture::dimensions(&photo).map_err(|_| UNAVAILABLE)?;
    Ok(photo)
}
pub(crate) fn validate(ctx: &App, all: &V) -> Res<()> {
    read(ctx, all).map(drop)
}

fn glass_values(all: &V) -> Res<V> {
    let active = revisions::configured(all, "V02")?;
    let parameter = |name: &str, ceiling: u64, base: u64| {
        if active {
            all[GLASS][name]
                .as_u64()
                .filter(|v| *v <= ceiling)
                .unwrap_or(base)
        } else {
            base
        }
    };
    Ok(
        json!({"enabled":active,"transparency":parameter("transparency",100,DEFAULT_TRANSPARENCY),"blur":parameter("blur",36,DEFAULT_BLUR)}),
    )
}
pub(crate) fn controls(all: &V, mut response: V) -> Res<V> {
    let glass = glass_values(all)?;
    response["glassEnabled"] = glass["enabled"].clone();
    let selected = revisions::configured(all, "V03")?;
    response["softEdgeSelected"] = json!(selected);
    response["softEdgeEnabled"] = json!(glass["enabled"] == true && selected);
    response["readingWidthEnabled"] = json!(revisions::configured(all, "F04")?);
    response["glass"] = glass;
    Ok(response)
}
pub(crate) fn save_glass(ctx: &App, args: &V) -> Res<V> {
    let transparency = args["transparency"].as_u64().filter(|v| *v <= 100);
    let blur = args["blur"].as_u64().filter(|v| *v <= 36);
    if transparency.is_none() || blur.is_none() || args.as_object().is_none_or(|v| v.len() != 2) {
        return Err("透明度须为 0 至 100 的整数，模糊半径须为 0 至 36 的整数。".into());
    }
    let data = settings::edit(ctx, |all| {
        if !revisions::configured(all, "V01")? || !available(ctx, all) {
            return Err("请先选择并开启浅色背景。".into());
        }
        if !revisions::configured(all, "V02")? {
            return Err("请先在分项回退中开启 V02。".into());
        }
        if all.get(GLASS).is_some_and(|v| !v.is_object()) {
            return Err("已有外观设置格式不匹配，未覆盖原设置。".into());
        }
        all[GLASS]["transparency"] = json!(transparency);
        all[GLASS]["blur"] = json!(blur);
        Ok(())
    })?;
    controls(
        &crate::parse_json(&data)?,
        json!({"saved":true,"notice":"浅色背景参数已保存在本机。"}),
    )
}

fn state(ctx: &App) -> Res<V> {
    let all = settings::original(ctx)?;
    let mut answer = controls(
        &all,
        json!({"enabled":false,"available":false,"hasImage":all.get(MARKER).is_some(),"kind":"image/jpeg","bytes":0,"width":0,"height":0}),
    )?;
    if !revisions::configured(&all, "V01")? {
        // 原版状态不解密、不解码、不向页面发送任何图片。
        answer["available"] = V::Bool(available(ctx, &all));
        return Ok(answer);
    }
    let Ok(photo) = read(ctx, &all) else {
        answer["notice"] = json!(UNAVAILABLE);
        return Ok(answer);
    };
    let (width, height) = picture::dimensions(&photo)?;
    let mut url = String::from("data:image/jpeg;base64,");
    STANDARD.encode_string(&photo, &mut url);
    answer["enabled"] = V::Bool(true);
    answer["available"] = V::Bool(true);
    answer["bytes"] = json!(photo.len());
    answer["width"] = json!(width);
    answer["height"] = json!(height);
    answer["previewUrl"] = V::String(url);
    Ok(answer)
}
fn discard(ctx: &App, name: &str) -> Res<()> {
    if !hex_id(name, 32, 32) {
        return Err(UNAVAILABLE.into());
    }
    let dir = folder(ctx);
    guard(&dir)?;
    let path = dir.join(format!("{name}.bin"));
    if let Err(error) = path.symlink_metadata()
        && error.kind() == std::io::ErrorKind::NotFound
    {
        return Ok(());
    }
    if !plain(&path) {
        return Err(UNAVAILABLE.into());
    }
    fs::remove_file(path).map_err(|_| "旧图缓存暂时无法移除。".into())
}
fn stage(ctx: &App, photo: &[u8]) -> Res<String> {
    let dir = folder(ctx);
    mkdir(&dir)?;
    let key = VaultKey::open_backup(&dir, true).map_err(|_| WRITE)?;
    let name = id();
    let sealed = key
        .seal_backup(photo, &format!("wallpaper/{name}"))
        .map_err(|_| WRITE)?;
    let file = dir.join(format!("{name}.bin"));
    if file.exists() {
        return Err(WRITE.into());
    }
    atomic(&file, &sealed, None).map_err(|_| WRITE)?;
    if !read(ctx, &json!({(MARKER):name})).is_ok_and(|stored| stored == photo) {
        let _ = discard(ctx, &name);
        return Err(WRITE.into());
    }
    Ok(name)
}
fn replace(ctx: &App, picture: Option<&[u8]>) -> Res<V> {
    // 先生成并校验新图，再与开关一起原子切换。锁冲突、写失败和取消都不能清空旧选择。
    let new = picture.map(|bytes| stage(ctx, bytes)).transpose()?;
    let mut old = None;
    let saved = settings::edit(ctx, |all| {
        old = token(all).map(str::to_owned);
        revisions::assign(all, "V01", new.is_some())?;
        if let Some(name) = &new {
            all[MARKER] = json!(name);
        } else {
            all.as_object_mut().ok_or(WRITE)?.remove(MARKER);
        }
        Ok(())
    });
    if let Err(reason) = saved {
        if let Some(name) = &new {
            let _ = discard(ctx, name);
        }
        return Err(reason);
    }
    let stale = old.is_some_and(|name| discard(ctx, &name).is_err());
    let mut answer = state(ctx)?;
    answer["notice"] = json!(if stale {
        "已更新外观，旧图缓存暂时无法移除。"
    } else if new.is_some() {
        "已应用本机浅色背景。"
    } else {
        "已移除 Studio 的背景缓存，原图未改动。"
    });
    Ok(answer)
}
fn run(ctx: &App, args: &V, picker: impl FnOnce() -> Res<Option<PathBuf>>) -> Res<V> {
    if args.as_object().is_none_or(|m| m.len() != 1) {
        return Err(CHOOSE.into());
    }
    match args["action"].as_str() {
        Some("state") => state(ctx),
        Some("choose") => {
            let Some(path) = picker()? else {
                let mut answer = state(ctx)?;
                answer["cancelled"] = V::Bool(true);
                return Ok(answer);
            };
            let photo = picture::prepare(&path)?;
            replace(ctx, Some(&photo))
        }
        Some("clear") => replace(ctx, None),
        Some(action @ ("enable" | "disable")) => {
            let on = action == "enable";
            revisions::change(ctx, "V01", on)?;
            let mut answer = state(ctx)?;
            answer["notice"] = json!(if on {
                "已开启浅色背景。"
            } else {
                "已恢复原版外观，保留本机背景。"
            });
            Ok(answer)
        }
        _ => Err(CHOOSE.into()),
    }
}
pub(crate) fn sidebar(ctx: &App, args: &V) -> Res<V> {
    run(ctx, args, picture::pick)
}
