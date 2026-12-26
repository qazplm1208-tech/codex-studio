//! 计量和分页与 c7 保持一致。存储、指纹和 Token 粗估使用 UTF-8 字节数，
//! 展示用列号和字符预算使用 UTF-16 码元，截断不会切开一个 Unicode 字符。
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy)]
pub struct Error(pub &'static str);

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self("本机归档文件无法读写，已保留原文")
    }
}

impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self("本机归档数据库暂时不可用，已保留原文")
    }
}

impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self("本地记录格式无效，已保留原文")
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn hash(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn tokens(s: &str) -> usize {
    s.len().div_ceil(4)
}

pub fn valid_thread(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 110
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 240
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.:@-".contains(&c))
}

pub fn valid_sig(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

pub fn head(s: &str, count: usize) -> &str {
    if count >= s.len() {
        return s;
    }
    let mut rest = count;
    for (index, ch) in s.char_indices() {
        if ch.len_utf16() > rest {
            return &s[..index];
        }
        rest -= ch.len_utf16();
    }
    s
}

pub fn tail(s: &str, count: usize) -> &str {
    if count >= s.len() {
        return s;
    }
    let mut rest = count;
    for (index, ch) in s.char_indices().rev() {
        if ch.len_utf16() > rest {
            return &s[index + ch.len_utf8()..];
        }
        rest -= ch.len_utf16();
    }
    s
}

pub fn is_link(info: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    info.file_attributes() & 0x400 != 0
}

pub fn regular(p: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(p) {
        Ok(meta) if meta.is_file() && !is_link(&meta) => Ok(Some(meta)),
        Ok(_) => Err(Error("归档文件位置不能为链接或目录")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn home_check(p: &Path) -> Result<()> {
    if !p.is_absolute() || p.file_name().and_then(|s| s.to_str()) != Some("live-compact") {
        return Err(Error("归档根目录不正确"));
    }
    directory_check(p)
}

pub fn directory_check(p: &Path) -> Result<()> {
    if !p.is_absolute() {
        return Err(Error("需要本地绝对路径"));
    }
    for part in p.ancestors() {
        match fs::symlink_metadata(part) {
            Ok(meta) if meta.is_dir() && !is_link(&meta) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            _ => return Err(Error("归档目录不能指向其他位置")),
        }
    }
    Ok(())
}

/// 与旧版控制器保持一致，两个引擎都在唤醒归档之前读取这个开关。
/// 如果存在内容未知的手工标记，只保留它，绝不删除或覆盖。
pub fn sync_disabled(home: &Path, enabled: bool) -> Result<()> {
    use std::io::Write;
    home_check(home)?;
    let path = home.join("disabled");
    let info = regular(&path)?;
    if enabled {
        if info.is_some_and(|m| m.len() == 1) {
            match fs::read(&path) {
                Ok(bytes) if bytes == b"1" => match fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                },
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
    } else if info.is_none() {
        fs::create_dir_all(home)?;
        match fs::File::create_new(&path) {
            Ok(mut file) => file.write_all(b"1")?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && regular(&path)?.is_some() => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_and_utf8() {
        assert_eq!(head("甲🍊乙", 2), "甲");
        assert_eq!(tail("甲🍊乙", 3), "🍊乙");
        assert_eq!(tokens("甲🍊乙"), 3);
        assert!(valid_thread("a-123"));
        assert!(!valid_thread("a/123"));
        assert!(valid_id("a:part3"));
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(self.0)
    }
}
impl std::error::Error for Error {}
