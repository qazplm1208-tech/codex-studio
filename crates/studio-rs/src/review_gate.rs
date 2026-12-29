// 启动器和两种引擎共用只读协议。按本机线程身份取状态，不需要会话标题、正文或登录信息。
// 只有启动器的受信任主框架操作可以写；引擎不提供设置这些开关的模型工具。
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

pub(crate) const UNAVAILABLE: &str = "无法核实这条会话的审查设置，已保留现状。";
pub(crate) const DIRECTORY: &str = "change-review-v1";
pub(crate) type Checked<T> = Result<T, &'static str>;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Choices {
    pub(crate) v: u8,
    pub(crate) key: String,
    pub(crate) review: Option<String>,
    pub(crate) scope: Option<String>,
}

impl Choices {
    pub(crate) fn version(&self, field: &str) -> &str {
        match field {
            "review" => self.review.as_deref(),
            "scope" => self.scope.as_deref(),
            _ => None,
        }.unwrap_or("off")
    }
    fn valid(&self, key: &str) -> bool {
        let valid = |raw: &str, names: &[&str]| {
            raw.split_once(':').is_some_and(|(mode,id)| {
                names.contains(&mode) && id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            })
        };
        self.v == 1 && self.key == key && self.review.is_some()
            && self.review.as_ref().is_none_or(|r|valid(r,&["review"]))
            && self.scope.as_ref().is_none_or(|r|valid(r,&["user","agent"]))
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

pub(crate) fn current(home: &Path, thread: &str) -> Checked<Choices> {
    let (path,key) = location(home,thread)?;
    let inactive = || Choices { v: 1,key:key.clone(),review:None,scope:None };
    // 默认关闭的会话不会创建任何目录、登记或数据文件。
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind()==ErrorKind::NotFound => return Ok(inactive()),
        Ok(m) if m.is_file() && regular(&m) && m.len()<=1024 => (),
        _ => return Err(UNAVAILABLE),
    }
    for dir in path.ancestors().skip(1) {
        let m = fs::symlink_metadata(dir).map_err(|_| UNAVAILABLE)?;
        if !m.is_dir() || !regular(&m) { return Err(UNAVAILABLE); }
    }
    let mut options=OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let f=options.open(&path).map_err(|_| UNAVAILABLE)?;
    let meta=f.metadata().map_err(|_| UNAVAILABLE)?;
    if !regular(&meta) || !meta.is_file() || meta.len()>1024 { return Err(UNAVAILABLE); }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::*;
        let mut info=BY_HANDLE_FILE_INFORMATION::default();
        // 同一记录不能是另一处文件的硬链接。
        if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) }==0
            || info.nNumberOfLinks!=1 { return Err(UNAVAILABLE); }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink()!=1 { return Err(UNAVAILABLE); }
    }
    let mut bytes=Vec::with_capacity(meta.len() as usize);
    f.take(1025).read_to_end(&mut bytes).map_err(|_| UNAVAILABLE)?;
    if bytes.len()>1024 { return Err(UNAVAILABLE); }
    let record:serde_json::Value=serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?;
    if !record.as_object().is_some_and(|o|o.len()==4 && o.contains_key("review") && o.contains_key("scope")) {
        return Err(UNAVAILABLE);
    }
    let data:Choices=serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?;
    if !data.valid(&key) { return Err(UNAVAILABLE); }
    Ok(data)
}

pub(crate) fn generation(home: &Path, thread: &str) -> Checked<Option<String>> {
    Ok(current(home,thread)?.review)
}

pub(crate) fn scope_generation(home: &Path, thread: &str) -> Checked<Option<String>> {
    Ok(current(home,thread)?.scope)
}
