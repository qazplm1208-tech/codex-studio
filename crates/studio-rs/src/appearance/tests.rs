//! 所有样本在本次临时目录生成，不读取桌面、系统壁纸、个人文件或用户目录列表。
use super::*;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::{io::Cursor, path::Path};

fn lab() -> (tempfile::TempDir, App) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().to_owned();
    let ctx = App {
        root: base.join("安装样本"),
        home: base.join("home"),
        sqlite: base.join("home"),
        local: base.clone(),
        store: base.join("store"),
    };
    fs::create_dir_all(&ctx.root).unwrap();
    fs::write(
        ctx.prefs(),
        br#"{"performanceMode":"light","unknown":[1,false],"studioRevisions":{"B01":false}}"#,
    )
    .unwrap();
    (temp, ctx)
}
fn image_file(path: &Path, kind: ImageFormat, width: u32, height: u32) {
    let sample = RgbaImage::from_fn(width, height, |x, y| {
        Rgba([
            180,
            (x % 72 + 142) as u8,
            (y % 51 + 195) as u8,
            if x < 5 { 0 } else { 255 },
        ])
    });
    let image = DynamicImage::ImageRgba8(sample);
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, kind).unwrap();
    fs::write(path, bytes.into_inner()).unwrap();
}
fn action(ctx: &App, op: &str) -> Res<V> {
    run(ctx, &json!({"action":op}), || {
        panic!("只允许点击选图时打开对话框")
    })
}
fn choose(ctx: &App, path: &Path) -> Res<V> {
    run(ctx, &json!({"action":"choose"}), || Ok(Some(path.into())))
}
fn picture(answer: &V) -> Vec<u8> {
    let link = answer["previewUrl"].as_str().unwrap();
    assert!(link.starts_with("data:image/jpeg;base64,"));
    let decoded = STANDARD.decode(link.split_once(',').unwrap().1).unwrap();
    assert_eq!(decoded.len(), answer["bytes"]);
    assert!(decoded.len() <= super::picture::DISPLAY_LIMIT);
    assert!(serde_json::to_vec(answer).unwrap().len() <= 4 * 1024 * 1024);
    decoded
}

#[test]
fn no_image_or_extra_fields_cannot_trigger_a_read() {
    let (_temp, ctx) = lab();
    let before = fs::read(ctx.prefs()).unwrap();
    let empty = action(&ctx, "state").unwrap();
    assert_eq!(empty["enabled"], false);
    assert_eq!(empty["available"], false);
    assert_eq!(empty["hasImage"], false);
    assert!(empty.get("previewUrl").is_none());
    assert!(action(&ctx, "enable").is_err());
    assert!(revisions::change(&ctx, "V01", true).is_err());
    assert!(!folder(&ctx).exists());
    for args in [
        json!({}),
        json!({"path":"示例.jpg"}),
        json!({"action":"choose","path":"示例.jpg"}),
        json!({"action":"read"}),
        json!({"action":"state","source":"file:///example"}),
    ] {
        assert!(run(&ctx, &args, || panic!("不应打开选图窗口")).is_err());
    }
    assert!(
        crate::operations::call(&ctx, "studio_appearance", &json!({"action":"state"})).is_err()
    );
    assert_eq!(fs::read(ctx.prefs()).unwrap(), before);
}

#[test]
fn retained_picture_reopens_and_clears_without_publishing_any_image() {
    let (temp, ctx) = lab();
    let original = settings::original(&ctx).unwrap();
    let path = temp.path().join("合成检验.png");
    image_file(&path, ImageFormat::Png, 1586, 992);
    let before = fs::read(&path).unwrap();
    let picked = choose(&ctx, &path).unwrap();
    assert_eq!(picked["enabled"], true);
    assert_eq!(picked["available"], true);
    assert_eq!(picked["width"], 1586);
    assert_eq!(picked["height"], 992);
    let jpg = picture(&picked);
    let decoded = image::load_from_memory(&jpg).unwrap().into_rgb8();
    assert!(decoded.get_pixel(0, 0).0.iter().all(|v| *v > 232));
    let prefs = settings::original(&ctx).unwrap();
    assert!(!prefs.to_string().contains("合成检验") && !prefs.to_string().contains("base64"));
    let file = cache(&ctx, &prefs).unwrap();
    let encrypted = fs::read(&file).unwrap();
    assert!(!encrypted.windows(16).any(|s| s == &jpg[..16]));
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::rename(&path, path.with_extension("已移动")).unwrap();
    let disabled = action(&ctx, "disable").unwrap();
    assert_eq!(disabled["enabled"], false);
    assert_eq!(disabled["available"], true);
    assert_eq!(disabled["hasImage"], true);
    assert!(disabled.get("previewUrl").is_none());
    assert!(
        action(&ctx.clone(), "state")
            .unwrap()
            .get("previewUrl")
            .is_none()
    );
    let restored = action(&ctx.clone(), "enable").unwrap();
    assert!(picture(&restored) == jpg);
    let cancelled = run(&ctx, &json!({"action":"choose"}), || Ok(None)).unwrap();
    assert_eq!(cancelled["cancelled"], true);
    assert!(picture(&cancelled) == jpg);
    assert_eq!(settings::original(&ctx).unwrap(), prefs);
    let commands = revisions::list(&ctx).unwrap().to_string();
    assert!(!commands.contains("base64") && !commands.contains("合成检验"));
    assert!(revisions::enabled(&ctx, "V01") && !revisions::enabled(&ctx, "B01"));
    let cleared = action(&ctx, "clear").unwrap();
    assert_eq!(cleared["enabled"], false);
    assert_eq!(cleared["available"], false);
    assert_eq!(cleared["hasImage"], false);
    assert!(!file.exists());
    assert!(action(&ctx, "enable").is_err());
    assert_eq!(settings::original(&ctx).unwrap(), original);
}

#[test]
fn bad_change_or_busy_settings_leave_the_last_picture_intact() {
    let (temp, ctx) = lab();
    let source = temp.path().join("合成检验.webp");
    image_file(&source, ImageFormat::WebP, 451, 326);
    let first = choose(&ctx, &source).unwrap();
    let first_file = cache(&ctx, &settings::original(&ctx).unwrap()).unwrap();
    let invalid = temp.path().join("不能作为图片.png");
    fs::write(&invalid, b"not an image").unwrap();
    assert!(choose(&ctx, &invalid).is_err());
    assert!(choose(&ctx, Path::new(r"\\remote\no-share\test.png")).is_err());
    assert!(choose(&ctx, Path::new(r"relative.jpg")).is_err());
    assert!(choose(&ctx, Path::new(r"C:\temp\sample.txt:stream.jpg")).is_err());
    fs::copy(&source, &invalid).unwrap();
    assert!(choose(&ctx, &invalid).is_err());
    let too_large = temp.path().join("超出限制.jpg");
    fs::File::create_new(&too_large)
        .unwrap()
        .set_len(24 * 1024 * 1024 + 1)
        .unwrap();
    assert!(choose(&ctx, &too_large).is_err());
    let next = temp.path().join("第二张.jpg");
    image_file(&next, ImageFormat::Jpeg, 4000, 512);
    let held = crate::file_lock(&ctx.root.join(".studio-settings.lock")).unwrap();
    assert!(choose(&ctx, &next).is_err());
    drop(held);
    assert!(picture(&first) == picture(&state(&ctx).unwrap()));
    let second = choose(&ctx, &next).unwrap();
    assert_eq!(second["width"], 3840);
    assert!(
        second["height"]
            .as_u64()
            .is_some_and(|v| (491..=492).contains(&v))
    );
    assert!(!first_file.exists());
    let last = cache(&ctx, &settings::original(&ctx).unwrap()).unwrap();
    fs::write(&last, b"broken cache").unwrap();
    assert_eq!(state(&ctx).unwrap()["enabled"], false);
    assert_eq!(state(&ctx).unwrap()["hasImage"], true);
    assert!(action(&ctx, "enable").is_err());
    assert!(action(&ctx, "clear").is_ok());
    assert!(!last.exists());
}
