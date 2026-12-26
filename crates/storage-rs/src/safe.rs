//! 路径、只读数据库及临时文件。操作只接受本机绝对路径，校验每一级目录。
use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO,
    FILE_FLAG_OPEN_REPARSE_POINT, FileBasicInfo, GetFileInformationByHandle,
    GetFileInformationByHandleEx,
};

pub(crate) type Result<T> = std::result::Result<T, &'static str>;
const IO: &str = "本机文件不可用，请检查路径、权限和磁盘空间。";
const LINK: &str = "不支持带链接、重解析点或特殊设备的目录。";
const DB: &str = "本机数据库不可用，请稍后重试。";

pub(crate) fn local(p: &Path) -> bool {
    p.is_absolute()
        && matches!(p.components().next(),
        Some(Component::Prefix(pre)) if matches!(pre.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
        && !p.components().any(|x| {
            matches!(x, Component::ParentDir)
                || matches!(x,Component::Normal(s) if s.to_string_lossy().contains([':', '\0']))
        })
}

pub(crate) fn guard(dir: &Path) -> Result<()> {
    if !local(dir) {
        return Err(LINK);
    }
    for p in dir.ancestors() {
        match fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(LINK),
        }
    }
    Ok(())
}

pub(crate) fn directory(p: &Path) -> Result<()> {
    guard(p)?;
    fs::create_dir_all(p).map_err(|_| IO)?;
    guard(p)
}

pub(crate) fn regular(p: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(p) {
        Ok(v) if v.is_file() && v.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {
            Ok(Some(v))
        }
        Ok(_) => Err(LINK),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(IO),
    }
}

pub(crate) fn open_file(p: &Path) -> Result<File> {
    regular(p)?.ok_or(IO)?;
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(p)
        .map_err(|_| IO)?;
    let info = f.metadata().map_err(|_| IO)?;
    if !info.is_file() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(LINK);
    }
    Ok(f)
}

pub(crate) fn read_limit(path: &Path, max: usize) -> Result<Vec<u8>> {
    let file = open_file(path)?;
    let len = file.metadata().map_err(|_| IO)?.len();
    if len > max as u64 {
        return Err("文件超过允许读取的容量。");
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| IO)?;
    if bytes.len() != len as usize {
        return Err("读取时文件发生变化，需要重试。");
    }
    Ok(bytes)
}

pub(crate) fn config(root: &Path) -> Result<Value> {
    guard(root)?;
    let bytes = read_limit(&root.join("live-compact.json"), 32768)?;
    let data: Value = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
        .map_err(|_| "本机设置不是有效的 JSON。")?;
    if !data.is_object() {
        return Err("本机设置缺少必需字段。");
    }
    Ok(data)
}

pub(crate) fn hash(v: impl AsRef<[u8]>) -> String {
    studio_archive::util::hash(v)
}
pub(crate) fn time() -> u64 {
    studio_archive::util::now()
}
pub(crate) fn hex_id(n: usize) -> String {
    uuid::Uuid::new_v4().simple().to_string()[..n].to_owned()
}

pub(crate) fn with_suffix(p: &Path, s: &str) -> PathBuf {
    let mut name = OsString::from(p);
    name.push(s);
    PathBuf::from(name)
}

pub(crate) fn db_paths(path: &Path) -> Result<()> {
    guard(path.parent().ok_or(LINK)?)?;
    for suffix in ["", "-wal", "-shm", "-journal"] {
        regular(&with_suffix(path, suffix))?;
    }
    Ok(())
}

pub(crate) fn open_db(p: &Path, write: bool) -> Result<Connection> {
    db_paths(p)?;
    let flags = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let db = Connection::open_with_flags(
        p,
        flags | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|_| DB)?;
    db.busy_timeout(Duration::from_millis(3500))
        .map_err(|_| DB)?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA cache_size=-2048; PRAGMA temp_store=MEMORY;",
    )
    .map_err(|_| DB)?;
    if !write {
        db.execute_batch("PRAGMA query_only=ON;").map_err(|_| DB)?;
    }
    Ok(db)
}

pub(crate) fn stamp(p: &Path) -> Result<String> {
    // 同时记录文件标识、修改时间和 NTFS 变更时间。旧版戳不匹配时只重新读取一次，块仍按内容复用。
    let mut stamp = String::from("w1");
    for ext in ["", "-wal", "-journal"] {
        let name = with_suffix(p, ext);
        if regular(&name)?.is_none() {
            stamp.push_str("|-");
            continue;
        }
        let file = open_file(&name)?;
        let handle = file.as_raw_handle();
        let mut stat = BY_HANDLE_FILE_INFORMATION::default();
        let mut basic = FILE_BASIC_INFO::default();
        // 活跃 File 保证句柄有效，两份输出均使用对应系统结构的实际大小。
        if unsafe { GetFileInformationByHandle(handle, &mut stat) } == 0
            || unsafe {
                GetFileInformationByHandleEx(
                    handle,
                    FileBasicInfo,
                    (&mut basic as *mut FILE_BASIC_INFO).cast(),
                    std::mem::size_of::<FILE_BASIC_INFO>() as u32,
                )
            } == 0
        {
            return Err(IO);
        }
        let id = ((stat.nFileIndexHigh as u64) << 32) | stat.nFileIndexLow as u64;
        let size = ((stat.nFileSizeHigh as u64) << 32) | stat.nFileSizeLow as u64;
        stamp.push_str(&format!(
            "|{}:{}:{}:{}:{}",
            stat.dwVolumeSerialNumber, id, size, basic.LastWriteTime, basic.ChangeTime
        ));
    }
    Ok(stamp)
}

pub(crate) fn create(p: &Path) -> Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(p)
        .map_err(|_| "无法创建独立文件，位置已被占用或不可写。")
}

pub(crate) struct TempFile(pub PathBuf);
impl Drop for TempFile {
    fn drop(&mut self) {
        if regular(&self.0).is_ok_and(|m| m.is_some()) {
            let _ = fs::remove_file(&self.0);
        }
    }
}
pub(crate) fn publish(p: &Path, data: &[u8]) -> Result<()> {
    guard(p.parent().ok_or(LINK)?)?;
    if regular(p)?.is_some() {
        return Err("禁止覆盖已存在的快照文件。");
    }
    let tmp = with_suffix(p, &format!(".{}.part", hex_id(20)));
    let mut file = create(&tmp)?;
    let staged = TempFile(tmp);
    file.write_all(data)
        .and_then(|_| file.sync_all())
        .map_err(|_| IO)?;
    drop(file);
    use std::os::windows::ffi::OsStrExt;
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<u16>>()
    };
    let from = wide(&staged.0);
    let to = wide(p);
    // MoveFileW 在目标存在时失败，不得覆盖其他实例已提交的文件。
    if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(from.as_ptr(), to.as_ptr()) }
        == 0
    {
        return Err("独立文件发布未完成，请重新核对备份目录。");
    }
    Ok(())
}
