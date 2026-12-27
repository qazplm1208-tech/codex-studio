//! 本地附件按可见性加载。只处理后端给出的磁盘文件；Markdown 内图片不在这里解码。
//! 解码在线程上执行，不保留原图；同一时间只接收一个有上限的缩略图。
use super::super::{
    api::Wake,
    paint::{Canvas, Image},
};
use std::{
    collections::VecDeque,
    fs::{self, File},
    os::windows::{fs::MetadataExt, io::AsRawHandle},
    path::{Component, Path, PathBuf, Prefix},
    sync::mpsc,
    thread,
};
use windows::Win32::{
    Graphics::Imaging::*,
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
};
struct Pixels {
    w: u32,
    h: u32,
    rows: Vec<u8>,
}
fn decode(path: &Path) -> Option<Pixels> {
    if !matches!(path.components().next(),Some(Component::Prefix(p))if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
        || !path.is_absolute()
    {
        return None;
    }
    if path.components().any(|p| matches!(p, Component::ParentDir)) {
        return None;
    }
    for parent in path.ancestors().skip(1) {
        if fs::symlink_metadata(parent).ok()?.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len() > 32 * 1024 * 1024 {
        return None;
    }
    let file = File::open(path).ok()?;
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFileHandle(
                file.as_raw_handle() as usize,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 40_000_000 || w > 24000 || h > 24000 {
            return None;
        }
        let down = (480. / w as f32).min(320. / h as f32).min(1.);
        w = ((w as f32 * down).round() as u32).max(1);
        h = ((h as f32 * down).round() as u32).max(1);
        let thumb = factory.CreateBitmapScaler().ok()?;
        thumb
            .Initialize(&frame, w, h, WICBitmapInterpolationModeFant)
            .ok()?;
        let output = factory.CreateFormatConverter().ok()?;
        output
            .Initialize(
                &thumb,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let mut rows = vec![0; w as usize * h as usize * 4];
        output.CopyPixels(std::ptr::null(), w * 4, &mut rows).ok()?;
        Some(Pixels { w, h, rows })
    }
}
enum Entry {
    Pending(Pixels),
    View(Image),
    Failed,
}
#[derive(Default)]
pub struct Pictures {
    wake: Option<Wake>,
    cache: VecDeque<(PathBuf, Entry)>,
    inflight: Option<(PathBuf, mpsc::Receiver<Option<Pixels>>)>,
}
impl Pictures {
    pub fn bind(&mut self, wake: Wake) {
        self.wake = Some(wake)
    }
    pub fn reset(&mut self) {
        self.cache.clear();
        self.inflight = None
    }
    pub fn poll(&mut self) -> bool {
        let Some((file, rx)) = &self.inflight else {
            return false;
        };
        let value = match rx.try_recv() {
            Ok(Some(p)) => Entry::Pending(p),
            Err(mpsc::TryRecvError::Empty) => return false,
            _ => Entry::Failed,
        };
        self.cache.push_front((file.clone(), value));
        self.inflight = None;
        true
    }
    pub fn get(&mut self, path: &Path, c: &Canvas, light: bool) -> Option<&Image> {
        if let Some(i) = self.cache.iter().position(|(p, _)| p == path) {
            let mut value = self.cache.remove(i)?;
            if let Entry::Pending(p) = value.1 {
                value.1 = match c.image(&p.rows, p.w, p.h) {
                    Some(img) => Entry::View(img),
                    None => Entry::Failed,
                };
            }
            self.cache.push_front(value);
        } else if let Some(wake) = self.wake.clone()
            && self.inflight.is_none()
        {
            let (tx, rx) = mpsc::sync_channel(1);
            let target = path.to_owned();
            if thread::Builder::new()
                .name("studio-picture".into())
                .spawn(move || {
                    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
                    let out = if initialized { decode(&target) } else { None };
                    if initialized {
                        unsafe { CoUninitialize() }
                    }
                    if tx.send(out).is_ok() {
                        wake.notify()
                    }
                })
                .is_ok()
            {
                self.inflight = Some((path.to_owned(), rx))
            }
            return None;
        } else {
            return None;
        }
        self.cache.truncate(if light { 6 } else { 18 });
        match &self.cache.front()?.1 {
            Entry::View(img) => Some(img),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trusted_local_bitmap_is_scaled_without_sources_on_network() {
        use std::io::Write;
        assert!(decode(Path::new(r"\\localhost\不读取\样例.bmp")).is_none());
        assert!(decode(Path::new("相对路径.bmp")).is_none());
        let dir = std::env::temp_dir();
        let file = dir.join(format!(
            "studio-ui-thumb-{}-{}.bmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut sample = Vec::from(&b"BM"[..]);
        for n in [70u32, 0, 54, 40, 2, 2, 0x0018_0001, 0, 16, 0, 0, 0, 0] {
            sample.extend_from_slice(&n.to_le_bytes())
        }
        sample.extend_from_slice(&[
            64, 48, 255, 11, 78, 135, 0, 0, 64, 48, 255, 11, 78, 135, 0, 0,
        ]);
        assert_eq!(sample.len(), 70);
        let mut handle = File::create_new(&file).unwrap();
        handle.write_all(&sample).unwrap();
        drop(handle);
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let image = decode(&file);
        if initialized {
            unsafe { CoUninitialize() }
        }
        if fs::read(&file).unwrap() == sample {
            fs::remove_file(&file).unwrap()
        }
        let loaded = image.unwrap();
        assert_eq!((loaded.w, loaded.h, loaded.rows.len()), (2, 2, 16));
        assert_eq!(&loaded.rows[..4], &[64, 48, 255, 255]);
    }
}
