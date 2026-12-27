//! 只读取系统单选框返回的本机文件。校验后重编码为静态 JPEG，丢弃原路径、元数据和附带内容。
use crate::{Res, guard, wide};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage,
    codecs::jpeg::JpegEncoder, imageops::FilterType,
};
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{Cursor, Read},
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::{
    Storage::FileSystem::*,
    System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
    UI::Controls::Dialogs::*,
};

const INPUT_LIMIT: u64 = 24 * 1024 * 1024;
const EDGE: u32 = 16384;
const PIXELS: u64 = 24_000_000;
const DISPLAY_EDGE: u32 = 3840;
pub(super) const DISPLAY_LIMIT: usize = 2816 * 1024;
const BAD_PATH: &str = "请选择已保存在本地磁盘上的普通图片，不支持链接、网络或云端占位文件。";
const BAD_TYPE: &str = "请选择有效的 JPG、PNG 或 WebP 图片。";
const TOO_LARGE: &str = "图片过大。请选择不超过 24 MiB、2400 万像素的图片。";

pub(super) fn pick() -> Res<Option<PathBuf>> {
    let mut buffer = vec![0u16; 32768];
    let title = wide("选择 Studio 浅色背景");
    let filters = wide("本机图片（JPG、PNG、WebP）\0*.jpg;*.jpeg;*.png;*.webp\0");
    let mut options = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrTitle: title.as_ptr(),
        lpstrFilter: filters.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_EXPLORER
            | OFN_HIDEREADONLY
            | OFN_NODEREFERENCELINKS,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut options) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(None)
        } else {
            Err("无法打开本机图片选择窗口。".into())
        };
    }
    let end = buffer.iter().position(|c| *c == 0).ok_or(BAD_PATH)?;
    Ok(Some(PathBuf::from(OsString::from_wide(&buffer[..end]))))
}

fn local(path: &Path) -> Res<()> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err(BAD_PATH.into());
    };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
        return Err(BAD_PATH.into());
    };
    if parts.next() != Some(Component::RootDir)
        || parts.any(|c| !matches!(c,Component::Normal(v) if !v.to_string_lossy().contains(':')))
    {
        return Err(BAD_PATH.into());
    }
    let root = wide(format!("{}:\\", drive as char));
    if !matches!(
        unsafe { GetDriveTypeW(root.as_ptr()) },
        DRIVE_FIXED | DRIVE_REMOVABLE
    ) {
        return Err(BAD_PATH.into());
    }
    guard(path.parent().ok_or(BAD_PATH)?).map_err(|_| BAD_PATH)?;
    Ok(())
}
fn check_file(info: &fs::Metadata) -> Res<()> {
    if !info.is_file()
        || info.file_attributes()
            & (FILE_ATTRIBUTE_REPARSE_POINT
                | FILE_ATTRIBUTE_OFFLINE
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
                | FILE_ATTRIBUTE_RECALL_ON_OPEN)
            != 0
    {
        return Err(BAD_PATH.into());
    }
    if info.len() > INPUT_LIMIT {
        return Err(TOO_LARGE.into());
    }
    Ok(())
}
fn checked_image(path: &Path) -> Res<DynamicImage> {
    local(path)?;
    let kind = match path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "png" => ImageFormat::Png,
        "webp" => ImageFormat::WebP,
        _ => return Err(BAD_TYPE.into()),
    };
    check_file(&path.symlink_metadata().map_err(|_| BAD_PATH)?)?;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| BAD_PATH)?;
    let meta = file.metadata().map_err(|_| BAD_PATH)?;
    check_file(&meta)?;
    let mut raw = Vec::with_capacity(meta.len() as usize);
    file.take(INPUT_LIMIT + 1)
        .read_to_end(&mut raw)
        .map_err(|_| BAD_PATH)?;
    if raw.len() as u64 != meta.len() || image::guess_format(&raw).ok() != Some(kind) {
        return Err(BAD_TYPE.into());
    }
    let mut reader = ImageReader::with_format(Cursor::new(raw), kind);
    let mut limits = Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits.max_image_width = Some(EDGE);
    limits.max_image_height = Some(EDGE);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| BAD_TYPE)?;
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || u64::from(w) * u64::from(h) > PIXELS
        || decoder.total_bytes() > 96 * 1024 * 1024
    {
        return Err(TOO_LARGE.into());
    }
    let orientation = decoder.orientation().map_err(|_| BAD_TYPE)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| BAD_TYPE)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn opaque(image: DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }
    let rgba = image.into_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let blend =
            |channel: u8| ((channel as u32 * a as u32 + 255 * (255 - a as u32) + 127) / 255) as u8;
        image::Rgb([blend(r), blend(g), blend(b)])
    })
}
pub(super) fn prepare(path: &Path) -> Res<Vec<u8>> {
    let mut original = checked_image(path)?;
    if original.width().max(original.height()) > DISPLAY_EDGE {
        original = original.resize(DISPLAY_EDGE, DISPLAY_EDGE, FilterType::Triangle);
    }
    let mut picture = opaque(original);
    // 通常第一次编码即可保留分辨率。对细节极密的超大图先调质量，再做等比缩小。
    for attempt in 0..3 {
        for quality in [94, 90, 84, 78] {
            let mut data = Vec::new();
            JpegEncoder::new_with_quality(&mut data, quality)
                .encode_image(&picture)
                .map_err(|_| "无法制作本机显示图。")?;
            if data.len() <= DISPLAY_LIMIT {
                return Ok(data);
            }
        }
        if attempt < 2 {
            let limit = picture.width().max(picture.height()) * 4 / 5;
            picture = DynamicImage::ImageRgb8(picture)
                .thumbnail(limit, limit)
                .into_rgb8();
        }
    }
    Err("这张图片无法在显示上限内保留清晰度，请换一张。".into())
}
pub(super) fn dimensions(data: &[u8]) -> Res<(u32, u32)> {
    let (w, h) = ImageReader::with_format(Cursor::new(data), ImageFormat::Jpeg)
        .into_dimensions()
        .map_err(|_| BAD_TYPE)?;
    if w == 0 || h == 0 || w.max(h) > DISPLAY_EDGE {
        return Err(BAD_TYPE.into());
    }
    Ok((w, h))
}
