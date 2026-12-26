//! 本机编译的程序不能携带构建用户的原始目录或短目录。只输出失败组件名，不输出命中内容。
use super::{Result, plain};
use std::{io::Read, path::Path};
#[path = "../../windows-path.rs"]
mod windows_path;
pub(super) struct Check {
    keys: Vec<Vec<u8>>,
    keep: usize,
}
impl Check {
    pub fn new() -> Result<Self> {
        let path = std::env::var("USERPROFILE").map_err(|_| "没有有效的构建用户目录。")?;
        if !Path::new(&path).is_absolute() {
            return Err("构建用户目录应为绝对路径。".into());
        }
        let mut paths = vec![path];
        if let Some(short) = windows_path::short_prefix(&paths[0]) {
            paths.push(short)
        }
        Ok(Self::prefixes(paths))
    }
    fn prefixes(paths: Vec<String>) -> Self {
        let mut keys = vec![];
        for p in paths {
            for sep in ["\\", "/"] {
                let mut prefix = p
                    .trim_end_matches(['\\', '/'])
                    .replace(['\\', '/'], sep)
                    .to_ascii_lowercase();
                prefix.push_str(sep);
                keys.push(prefix.as_bytes().to_vec());
                // 搜索区是按字节折叠 ASCII，宽字符的高、低字节必须做完全相同的变换。
                let mut wide: Vec<u8> = prefix.encode_utf16().flat_map(u16::to_le_bytes).collect();
                wide.make_ascii_lowercase();
                keys.push(wide);
            }
        }
        let keep = keys.iter().map(Vec::len).max().unwrap_or(1) - 1;
        Self { keys, keep }
    }
    fn scan(&self, mut source: impl Read, chunk: usize) -> Result<bool> {
        let mut data = vec![0u8; chunk + self.keep];
        let mut old = 0;
        let search = self
            .keys
            .iter()
            .map(memchr::memmem::Finder::new)
            .collect::<Vec<_>>();
        loop {
            let n = source
                .read(&mut data[old..])
                .map_err(|_| "读取构建路径检查样本失败。")?;
            if n == 0 {
                return Ok(true);
            }
            let end = old + n;
            data[old..end].make_ascii_lowercase();
            if search.iter().any(|s| s.find(&data[..end]).is_some()) {
                return Ok(false);
            }
            old = end.min(self.keep);
            data.copy_within(end - old..end, 0)
        }
    }
    pub fn file(&self, path: &Path) -> Result<()> {
        if self.scan(plain(path)?, 1024 * 1024)? {
            return Ok(());
        }
        Err(format!(
            "{} 仍含构建用户的目录信息。请检查编译器的路径映射后重新构建。",
            path.file_name().unwrap_or_default().to_string_lossy()
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variants_and_boundaries() {
        let scanner = Check::prefixes(vec![
            r"X:\profiles\测试 build".into(),
            r"X:\PROFIL~1\build~1".into(),
        ]);
        for name in [
            "x:/profiles/测试 build/model.rs",
            r"X:\PROFIL~1\BUild~1\source.cpp",
        ] {
            let bytes = name
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>();
            for cap in [1, 7, 31, 256] {
                assert!(!scanner.scan(name.as_bytes(), cap).unwrap());
                assert!(!scanner.scan(bytes.as_slice(), cap).unwrap());
            }
        }
        assert!(
            scanner
                .scan(&b"studio-build/src/runtime.rs"[..], 3)
                .unwrap()
        );
    }
}
