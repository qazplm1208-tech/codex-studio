//! 共享文件约束。所有由安装清单给出的相对路径都在目标目录内拼接并逐段检查。
use crate::fault::{Fault, IoResult, Result, check, retry_io};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs::{self, File, Metadata, OpenOptions},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    ptr,
};
use windows_sys::Win32::{
    Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        GetDiskFreeSpaceExW, GetDriveTypeW, MOVEFILE_WRITE_THROUGH, MoveFileExW, ReplaceFileW,
    },
    System::WindowsProgramming::DRIVE_REMOTE,
    UI::Shell::{CSIDL_LOCAL_APPDATA, SHGetFolderPathW},
};

pub fn wide(name: impl AsRef<OsStr>) -> Vec<u16> {
    name.as_ref().encode_wide().chain([0]).collect()
}

pub fn long_path(path: &Path) -> Vec<u16> {
    let text = path.as_os_str();
    if text.encode_wide().count() >= 240
        && path.is_absolute()
        && !text.to_string_lossy().starts_with(r"\\")
    {
        let mut extended = OsString::from(r"\\?\");
        extended.push(text);
        return wide(extended);
    }
    wide(text)
}

pub fn uuid(n: usize) -> String {
    uuid::Uuid::new_v4().simple().to_string()[..n].to_owned()
}

pub fn hex(s: &str, expected: usize) -> bool {
    s.len() == expected
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

pub fn version(s: &str) -> Option<[u32; 4]> {
    let mut v = [0; 4];
    let mut fields = s.split('.');
    for x in &mut v {
        let field = fields.next()?;
        *x = field.parse().ok()?;
        if x.to_string() != field || *x > 65535 {
            return None;
        }
    }
    fields.next().is_none().then_some(v)
}

pub fn build_number(s: &str) -> Option<u32> {
    let label = s.strip_prefix("0.177.4-c")?;
    let value: u32 = label.parse().ok()?;
    (value > 0 && value <= 65535 && value.to_string() == label).then_some(value)
}

pub fn trim_extended(path: &Path) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(name) => PathBuf::from(name),
        None => path.to_owned(),
    }
}

pub fn label(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| Fault::new(12, "无法表示安装路径，请使用普通本地目录。"))
}

pub fn lower(path: &Path) -> String {
    trim_extended(path)
        .to_string_lossy()
        .replace('/', "\\")
        .to_lowercase()
}

pub fn same(a: &Path, b: &Path) -> bool {
    lower(a) == lower(b)
}

pub fn special(path: &Path, prefix: &str, n: usize) -> bool {
    path.file_name()
        .and_then(OsStr::to_str)
        .and_then(|s| s.strip_prefix(prefix))
        .is_some_and(|v| hex(v, n))
}

pub fn folder(id: u32) -> Result<PathBuf> {
    let mut buf = [0u16; 260];
    let status = unsafe {
        SHGetFolderPathW(
            ptr::null_mut(),
            id as i32,
            ptr::null_mut(),
            0,
            buf.as_mut_ptr(),
        )
    };
    if status != 0 {
        return Err(Fault::new(12, "无法查询当前用户目录。").with(status as u32));
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    local_dir(Path::new(&OsString::from_wide(&buf[..n])))
}

pub fn local_root() -> Result<PathBuf> {
    if let Some(v) = std::env::var_os("LOCALAPPDATA").filter(|s| !s.is_empty()) {
        local_dir(&PathBuf::from(v))
    } else {
        folder(CSIDL_LOCAL_APPDATA)
    }
}

pub fn safe_part(s: &str) -> bool {
    if s.is_empty()
        || s == "."
        || s == ".."
        || s.ends_with([' ', '.'])
        || s.encode_utf16().count() > 255
        || s.chars()
            .any(|v| v < ' ' || matches!(v, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
    {
        return false;
    }
    let stem = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    if let Some(tail) = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
    {
        if tail.chars().count() == 1
            && tail
                .chars()
                .all(|c| c.is_ascii_digit() || "¹²³".contains(c))
        {
            return false;
        }
    }
    true
}

pub fn valid_name(rel: &str) -> bool {
    !rel.is_empty() && rel.encode_utf16().count() < 4096 && rel.split(['\\', '/']).all(safe_part)
}

pub fn local_dir(path: &Path) -> Result<PathBuf> {
    let path = trim_extended(path);
    let s = label(&path)?.replace('/', "\\");
    let raw = s.as_bytes();
    check(
        raw.len() >= 4 && raw[0].is_ascii_alphabetic() && raw[1] == b':' && raw[2] == b'\\',
        12,
        "安装位置必须是带盘符的本地目录。",
    )?;
    let device = unsafe { GetDriveTypeW(wide(&s[..3]).as_ptr()) };
    check(
        device != DRIVE_REMOTE,
        12,
        "安装与校验目录不得指向网络驱动器。",
    )?;
    let body = s.trim_end_matches('\\');
    check(
        body.len() > 3 && valid_name(&body[3..]),
        12,
        "安装位置包含无效的路径分段。",
    )?;
    Ok(PathBuf::from(body))
}

pub fn under(root: &Path, rel: &str) -> Result<PathBuf> {
    check(valid_name(rel), 12, "安装清单中的文件路径无效。")?;
    let result = root.join(rel.replace('/', "\\"));
    check(result.starts_with(root), 12, "安装文件超出指定目录。")?;
    Ok(result)
}

pub fn meta(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn regular(metadata: &Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 && !metadata.is_symlink()
}

pub fn inspect_dir(path: &Path) -> Result<bool> {
    match meta(path).stage(12, "核对目录")? {
        None => Ok(false),
        Some(m) => {
            check(
                regular(&m) && m.is_dir(),
                12,
                "安装路径包含非目录或重解析点，已保留原内容。",
            )?;
            Ok(true)
        }
    }
}

pub fn inspect_file(path: &Path) -> Result<Option<u64>> {
    let Some(info) = meta(path).stage(12, "核对文件")? else {
        return Ok(None);
    };
    check(
        regular(&info) && info.is_file(),
        12,
        "所需文件不是普通文件，已停止。",
    )?;
    Ok(Some(info.len()))
}

pub fn guard(dir: &Path) -> Result<()> {
    for d in dir.ancestors().filter(|x| !x.as_os_str().is_empty()) {
        inspect_dir(d)?;
    }
    Ok(())
}

pub fn ensure_dir(dir: &Path) -> Result<()> {
    guard(dir)?;
    retry_io(|| fs::create_dir_all(dir)).stage(18, "创建工作目录")?;
    guard(dir)
}

pub fn parent(path: &Path) -> Result<&Path> {
    path.parent()
        .ok_or_else(|| Fault::new(12, "缺少有效的上级目录。"))
}

pub fn directory_empty(dir: &Path) -> Result<bool> {
    check(inspect_dir(dir)?, 12, "目录不存在。")?;
    let mut files = fs::read_dir(dir).stage(12, "查看目录")?;
    Ok(files.next().transpose().stage(12, "查看目录项")?.is_none())
}

pub fn capacity(path: &Path) -> Result<u64> {
    let drive = local_dir(path)?;
    let root = &label(&drive)?[..3];
    let mut available = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide(root).as_ptr(),
            &mut available,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(Fault::io(15, "查询磁盘空间", io::Error::last_os_error()));
    }
    Ok(available)
}

// 卸载前先确认安装清单中的程序文件都允许移除。仅申请访问，不设置删除标志。
pub fn removal_ready(path: &Path) -> Result<()> {
    let file = retry_io(|| {
        OpenOptions::new()
            .access_mode(DELETE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
    })
    .stage(19, "卸载前检查文件占用")?;
    let info = file.metadata().stage(19, "核对待移除文件")?;
    check(
        regular(&info) && info.is_file() && info.file_attributes() & FILE_ATTRIBUTE_READONLY == 0,
        19,
        "程序文件被设为只读或已改变，原安装保持不变。",
    )
}

pub fn unlock_read(path: &Path) -> io::Result<File> {
    let file = retry_io(|| {
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
    })?;
    let m = file.metadata()?;
    if m.is_file() && regular(&m) {
        Ok(file)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "读取目标不是普通文件。",
        ))
    }
}

pub fn open_new(path: &Path) -> io::Result<File> {
    retry_io(|| {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
    })
}

pub fn small_file(path: &Path, max: u64) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    unlock_read(path)
        .stage(12, "打开本地文件")?
        .take(max + 1)
        .read_to_end(&mut out)
        .stage(12, "读取本地文件")?;
    check(out.len() as u64 <= max, 12, "本地文件长度超出限制。")?;
    Ok(out)
}

pub fn decode<T: DeserializeOwned>(bytes: &[u8], code: i32, msg: &'static str) -> Result<T> {
    serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
        .map_err(|_| Fault::new(code, msg))
}

pub fn encode<T: Serialize>(item: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(item).map_err(|_| Fault::new(20, "无法序列化本机配置。"))
}

pub fn digest_file(file: &mut File) -> io::Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    io::copy(
        &mut BufReader::with_capacity(256 * 1024, &mut *file),
        &mut hash,
    )?;
    file.seek(SeekFrom::Start(0))?;
    Ok(format!("{:x}", hash.finalize()))
}

pub fn digest(path: &Path) -> Result<String> {
    let mut held = unlock_read(path).stage(14, "打开待验证文件")?;
    digest_file(&mut held).stage(14, "核对文件摘要")
}

pub fn copy_checked(from: &Path, to: &Path, expected: Option<&str>) -> Result<()> {
    let mut source = unlock_read(from).stage(14, "打开待装配文件")?;
    let required = match expected {
        Some(hash) => hash.to_owned(),
        None => digest_file(&mut source).stage(14, "核对源文件摘要")?,
    };
    let dir = parent(to)?;
    if !inspect_dir(dir)? {
        ensure_dir(dir)?;
    }
    let mut dest = open_new(to).stage(14, "创建候选文件")?;
    io::copy(&mut source, &mut dest).stage(14, "复制程序组件")?;
    drop(dest);
    check(
        digest(to)? == required,
        14,
        "装配后的文件摘要不符，请检查安装包和存储设备。",
    )
}

pub fn save_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut out = open_new(path)?;
    out.write_all(bytes)?;
    out.sync_all()
}

pub fn replace_file(from: &Path, to: &Path) -> Result<()> {
    check(
        parent(from)? == parent(to)?,
        12,
        "临时文件与目标文件必须位于同一目录。",
    )?;
    guard(parent(to)?)?;
    check(inspect_file(from)?.is_some(), 19, "临时文件不存在。")?;
    let exists = inspect_file(to)?.is_some();
    let src = long_path(from);
    let dst = long_path(to);
    retry_io(|| {
        // 保留目标 ACL，不使用忽略合并错误的标志。新建时不允许覆盖竞争者留下的文件。
        let ok = unsafe {
            if exists {
                ReplaceFileW(
                    dst.as_ptr(),
                    src.as_ptr(),
                    ptr::null(),
                    0,
                    ptr::null(),
                    ptr::null(),
                )
            } else {
                MoveFileExW(src.as_ptr(), dst.as_ptr(), MOVEFILE_WRITE_THROUGH)
            }
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    })
    .stage(19, "原子替换本机文件")
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = parent(path)?;
    guard(dir)?;
    inspect_file(path)?;
    let temp = dir.join(format!(".studio-write-{}.tmp", uuid(32)));
    let result = save_new(&temp, bytes)
        .stage(19, "写入临时配置")
        .and_then(|_| replace_file(&temp, path));
    if result.is_err() && inspect_file(&temp).is_ok_and(|v| v.is_some()) {
        let _ = fs::remove_file(&temp);
    }
    result
}

// 只枚举普通文件与普通目录，不跟随符号链接、目录联接或挂载点。
pub fn walk(root: &Path) -> Result<(Vec<String>, Vec<PathBuf>)> {
    guard(root)?;
    let mut todo = vec![root.to_path_buf()];
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    while let Some(dir) = todo.pop() {
        check(
            inspect_dir(&dir)? && dir.starts_with(root),
            12,
            "工作目录发生变化，已停止。",
        )?;
        for child in fs::read_dir(&dir).stage(12, "遍历工作目录")? {
            let item = child.stage(12, "遍历工作目录项")?.path();
            let meta = fs::symlink_metadata(&item).stage(12, "检查文件属性")?;
            check(regular(&meta), 12, "目录中存在重解析点，拒绝跨目录读写。")?;
            let rel = label(
                item.strip_prefix(root)
                    .map_err(|_| Fault::new(12, "目录边界不匹配。"))?,
            )?;
            check(
                valid_name(rel) && seen.insert(rel.to_lowercase()),
                12,
                "目录里有同名或不安全的文件路径。",
            )?;
            if meta.is_dir() {
                todo.push(item);
            } else if meta.is_file() {
                files.push(rel.replace('/', "\\"));
            } else {
                return Err(Fault::new(12, "目录中出现特殊文件。"));
            }
        }
        dirs.push(dir);
    }
    Ok((files, dirs))
}

// 仅用于本程序本次创建的候选和探测目录。先整体检查，随后从叶子向根逐项清理。
pub fn discard(root: &Path, expected_parent: &Path, prefix: &str, n: usize) -> Result<()> {
    check(
        root.is_absolute() && parent(root)? == expected_parent && special(root, prefix, n),
        12,
        "临时目录不属于本次操作。",
    )?;
    let (files, dirs) = walk(root)?;
    let expected = fs::canonicalize(expected_parent).stage(12, "核验暂存根目录")?;
    let actual = fs::canonicalize(root).stage(12, "核验暂存目录")?;
    check(
        parent(&actual)? == expected && actual.file_name() == root.file_name(),
        12,
        "暂存目录的实际位置不匹配。",
    )?;
    for rel in files {
        let path = under(root, &rel)?;
        check(
            inspect_file(&path)?.is_some(),
            12,
            "待清理的临时文件已变化。",
        )?;
        retry_io(|| fs::remove_file(&path)).stage(19, "移除临时文件")?;
    }
    for d in dirs.into_iter().rev() {
        check(
            inspect_dir(&d)? && d.starts_with(root),
            12,
            "待清理的临时目录已变化。",
        )?;
        retry_io(|| fs::remove_dir(&d)).stage(19, "移除空的临时目录")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_name_checks() {
        for bad in [
            "",
            "/app",
            r"app\..\a",
            "app//x",
            "file.txt:extra",
            "trailing.",
            "a /b",
            "COM3.doc",
            "AUX.conf",
            r"\\?\C:\x",
        ] {
            assert!(!valid_name(bad));
        }
        for good in [
            "a/b",
            r"desktop\用户资料\程序.txt",
            "COM31.x",
            "resources/pkg/@lib",
        ] {
            assert!(valid_name(good));
        }
        assert!(local_dir(Path::new(r"\\server\share\app")).is_err());
        assert!(local_dir(Path::new(r"C:\work\..\app")).is_err());
        assert!(local_dir(Path::new(r"\\?\C:\测试\app")).is_ok());
    }

    #[test]
    fn version_formats() {
        assert_eq!(version("26.1218.6710.0"), Some([26, 1218, 6710, 0]));
        for v in ["1.2.3", "2.3.4.-1", "01.1.2.3", "2.3.4.5.6"] {
            assert!(version(v).is_none());
        }
        assert_eq!(build_number("0.177.4-c8"), Some(8));
        assert_eq!(build_number("0.177.4-c03"), None);
    }
}
