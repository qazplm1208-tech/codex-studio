// 启动器和两种引擎同读审查设置；只有可信侧栏可改设置。引擎只发布本轮的公开审查记录。
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(crate) const UNAVAILABLE: &str = "无法核实这条会话的审查设置，已保留现状。";
pub(crate) const DIRECTORY: &str = "change-review-v1";
pub(crate) type Checked<T> = Result<T, &'static str>;
const BUSY: &str = "正在保存审查记录，请稍后再试。";
const SAVE: &str = "无法安全保存这次审查操作，未放行写入。";
const LIMIT: u64 = 1024;

pub(crate) mod rail {
    include!("review_rail.rs");
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Choices {
    pub(crate) v: u8,
    pub(crate) key: String,
    pub(crate) review: Option<String>,
    pub(crate) scope: Option<String>,
    #[serde(default)]
    pub(crate) wait: bool,
    // 改等待偏好只换当前版本，保留原档位的历史。切换档位时同时轮换两者。
    #[serde(default)]
    pub(crate) series: Option<String>,
}

pub(crate) fn token(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

pub(crate) fn revision(value: &str) -> bool {
    value.strip_prefix("review:").is_some_and(token)
}

impl Choices {
    pub(crate) fn version(&self, field: &str) -> &str {
        match field {
            "review" => self.review.as_deref(),
            "scope" => self.scope.as_deref(),
            _ => None,
        }.unwrap_or("off")
    }

    pub(crate) fn series(&self) -> &str {
        self.series.as_deref().unwrap_or_else(|| self.version("review"))
    }

    fn valid(&self, key: &str) -> bool {
        self.key == key && self.review.as_deref().is_some_and(revision)
            && self.scope.as_ref().is_none_or(|s| s.split_once(':')
                .is_some_and(|(mode, id)| matches!(mode, "user" | "agent") && token(id)))
            && match self.v {
                1 => self.series.is_none() && !self.wait,
                2 => self.series.as_deref().is_some_and(revision),
                _ => false,
            }
    }
}

pub(crate) fn canonical(raw: &str) -> bool {
    raw.len()==36 && Uuid::parse_str(raw).is_ok_and(|id| !id.is_nil() && id.to_string()==raw)
}

pub(crate) fn location(home: &Path, thread: &str) -> Checked<(PathBuf, String)> {
    if !canonical(thread) || !home.is_absolute() || !home.ends_with("live-compact")
        || home.components().any(|p|matches!(p, Component::ParentDir))
    {
        return Err(UNAVAILABLE);
    }
    let key = format!("{:x}", Sha256::digest(format!("studio-change-review-v1\0{thread}")));
    Ok((home.join(DIRECTORY).join(format!("{key}.json")), key))
}

fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return false; }
    }
    !meta.file_type().is_symlink()
}

// 从根向内逐级核实，不先通过尚未核实的祖先探测文件。不存在才按未启用处理。
fn directory(path: &Path) -> Checked<bool> {
    for dir in path.ancestors().skip(1).collect::<Vec<_>>().into_iter().rev() {
        match fs::symlink_metadata(dir) {
            Ok(m) if m.is_dir() && regular(&m) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            _ => return Err(UNAVAILABLE),
        }
    }
    Ok(true)
}

fn opened(path: &Path, lock: bool) -> Checked<Option<File>> {
    if !directory(path)? { return if lock { Err(UNAVAILABLE) } else { Ok(None) }; }
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && regular(&m) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if !lock { return Ok(None); }
        }
        _ => return Err(UNAVAILABLE),
    }
    let mut options = OpenOptions::new();
    options.read(true).write(lock).create(lock);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::*;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        if lock { options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE); }
    }
    let file = options.open(path).map_err(|_| UNAVAILABLE)?;
    let meta = file.metadata().map_err(|_| UNAVAILABLE)?;
    if !regular(&meta) || !meta.is_file() { return Err(UNAVAILABLE); }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::*;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
            || info.nNumberOfLinks != 1 { return Err(UNAVAILABLE); }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 { return Err(UNAVAILABLE); }
    }
    Ok(Some(file))
}

fn read(path: &Path, limit: u64) -> Checked<Option<Vec<u8>>> {
    let Some(file) = opened(path, false)? else { return Ok(None) };
    let len = file.metadata().map_err(|_| UNAVAILABLE)?.len();
    if len > limit { return Err(UNAVAILABLE); }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|_| UNAVAILABLE)?;
    if bytes.len() as u64 != len { return Err(UNAVAILABLE); }
    Ok(Some(bytes))
}

// 只在一次小文件读改写中持锁，不跨模型调用、用户等待或代码写入。进程异常退出会释放锁。
pub(crate) fn writer(home: &Path, thread: &str) -> Checked<File> {
    let (file, _) = location(home,thread)?;
    let guard = opened(&file.with_file_name("writer.lock"),true)?.ok_or(BUSY)?;
    let start = Instant::now();
    loop {
        match guard.try_lock() {
            Ok(()) => return Ok(guard),
            Err(fs::TryLockError::WouldBlock) if start.elapsed() < Duration::from_millis(350) =>
                std::thread::sleep(Duration::from_millis(2)),
            _ => return Err(BUSY),
        }
    }
}

fn save(path: &Path, value: &impl Serialize, limit: u64) -> Checked<()> {
    let bytes = serde_json::to_vec(value).map_err(|_| SAVE)?;
    if bytes.len() as u64 > limit || !directory(path)? { return Err(SAVE); }
    let dir = path.parent().ok_or(SAVE)?;
    let mut tmp = tempfile::Builder::new().prefix(".review-").tempfile_in(dir).map_err(|_| SAVE)?;
    tmp.write_all(&bytes).and_then(|_| tmp.as_file().sync_all()).map_err(|_| SAVE)?;
    // 损坏、硬链接或重解析点都不能借保存操作被替换。
    drop(opened(path,false)?);
    tmp.persist(path).map_err(|_| SAVE)?;
    if read(path,limit)?.as_deref() != Some(bytes.as_slice()) { return Err(SAVE); }
    Ok(())
}

pub(crate) fn current(home: &Path, thread: &str) -> Checked<Choices> {
    let (path,key) = location(home,thread)?;
    let Some(bytes) = read(&path,LIMIT)? else {
        return Ok(Choices { v:2,key,review:None,scope:None,wait:false,series:None });
    };
    let data: Choices = serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?;
    // 旧版四字段偏好按原档位、默认不等待读取，首次主动修改时才升级。
    let record: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?;
    let count = if data.v == 1 { 4 } else { 6 };
    if !data.valid(&key) || !record.as_object().is_some_and(|o| o.len()==count
        && o.contains_key("review") && o.contains_key("scope")
        && (data.v==1 || o.contains_key("wait") && o.contains_key("series")))
    {
        return Err(UNAVAILABLE);
    }
    Ok(data)
}

// 仅供持有同一 writer 锁的侧栏设置事务使用。
pub(crate) fn store(home: &Path, thread: &str, data: &Choices) -> Checked<()> {
    let (path,key) = location(home,thread)?;
    if data.v != 2 || !data.valid(&key) { return Err(UNAVAILABLE); }
    save(&path,data,LIMIT)
}

pub(crate) fn generation(home: &Path, thread: &str) -> Checked<Option<String>> {
    Ok(current(home,thread)?.review)
}

pub(crate) fn scope_generation(home: &Path, thread: &str) -> Checked<Option<String>> {
    Ok(current(home,thread)?.scope)
}
