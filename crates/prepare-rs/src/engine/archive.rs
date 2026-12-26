//! 仅用 tar 读取普通文件的字节。即使上游带有 package/vendor 等前缀，也只匹配
//! 固定清单路径的完整段；不调用 unpack，不还原链接、权限和归档内的目录结构。
use super::{Builder, LIMIT};
use crate::{Result, source::component};
use flate2::read::MultiGzDecoder;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{self, Read},
};

const HEADER: &str = "codex-package.json";
// 上游独立包中的元数据多声明了未固定的 execServer。此摘要只用于辨认并拒绝写入
// 该元数据，获准发布的 206 字节原件仍必须匹配 pin.json，不能在本机改写或生成。
const EXTRA_HEADER_HASH: &str = "a3b7ec9054dd8d1f00f1c3239194f7b932227a5fa21dacc74c57974f60bc029f";
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Selection {
    Fixed,
    Runtime,
    Header,
}

fn confirm(src: &mut impl Read, len: u64, want: &str) -> Result<()> {
    let mut state = Sha256::new();
    let read = io::copy(src, &mut state).map_err(|_| "核对双源归档内容失败")?;
    if read != len || hex::encode(state.finalize()) != want {
        return Err("双源归档的成员摘要与指定来源不符".into());
    }
    Ok(())
}

fn name(path: &str, dir: bool) -> Result<&str> {
    if path.len() > 2048 || path.starts_with('/') || path.contains('\\') {
        return Err("引擎归档含绝对路径或不可识别的路径".into());
    }
    let mut path = path;
    while let Some(next) = path.strip_prefix("./") {
        path = next;
    }
    if dir {
        path = path.strip_suffix('/').unwrap_or(path);
        if matches!(path, "" | ".") {
            return Ok("");
        }
    }
    for part in path.split('/') {
        component(part)?
    }
    Ok(path)
}

pub(super) fn read(src: impl Read, dest: &mut Builder<'_>, selection: Selection) -> Result<()> {
    let mut seen = BTreeSet::new();
    let decoder = MultiGzDecoder::new(src).take(LIMIT + 1);
    let mut bundle = tar::Archive::new(decoder);
    let mut prefix: Option<String> = None;
    let mut size = 0u64;
    let entries = bundle.entries().map_err(|_| "无法打开官方引擎压缩包")?;
    for (at, entry) in entries.enumerate() {
        if at >= 2048 {
            return Err("引擎压缩包条目过多".into());
        }
        let mut item = entry.map_err(|_| "官方引擎归档结构不完整")?;
        let kind = item.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) || item.link_name_bytes().is_some() {
            return Err("归档中包含链接或不受支持的条目".into());
        }
        let len = item.size();
        size = size
            .checked_add(len)
            .filter(|n| *n <= LIMIT)
            .ok_or("展开内容过大")?;
        let bytes = item.path_bytes();
        let path = name(
            std::str::from_utf8(&bytes).map_err(|_| "引擎归档路径编码无效")?,
            kind.is_dir(),
        )?;
        if kind.is_dir() {
            continue;
        }
        let Some((fixed, head)) = dest.files.keys().find_map(|k| {
            let head = path.strip_suffix(k.as_str())?;
            (head.is_empty() || head.ends_with('/')).then_some((k.clone(), head))
        }) else {
            continue;
        };
        if prefix.as_deref().is_some_and(|v| v != head) {
            return Err("引擎归档内存在多个不同的程序根目录".into());
        }
        if prefix.is_none() {
            prefix = Some(head.to_owned());
        }
        if !seen.insert(fixed.clone()) {
            return Err(format!("引擎归档内出现重复的固定成员：{fixed}"));
        }
        match selection {
            Selection::Runtime if fixed == HEADER => {
                if len != 261 {
                    return Err("独立包的元数据长度异常".into());
                }
                confirm(&mut item, len, EXTRA_HEADER_HASH)?;
            }
            Selection::Header if fixed != HEADER => {
                // 补充源不能覆盖主包的程序，仍逐项验证两边的文件摘要。
                confirm(&mut item, len, &dest.files[&fixed])?;
            }
            _ => dest.install(&fixed, &mut item, len)?,
        }
    }
    if selection != Selection::Fixed && !seen.contains(HEADER) {
        return Err("双源归档缺少需要核验的 codex-package.json".into());
    }
    // 读到压缩流末尾才会校验 gzip 的尾部。tar 的结尾只允许零字节填充。
    let mut trailing = bundle.into_inner();
    let mut buffer = [0u8; 8192];
    loop {
        let n = trailing
            .read(&mut buffer)
            .map_err(|_| "压缩数据或尾部校验异常")?;
        if n == 0 {
            break;
        }
        if buffer[..n].iter().any(|&v| v != 0) {
            return Err("引擎归档含有额外内容".into());
        }
    }
    if trailing.limit() == 0 {
        return Err("引擎归档展开超过上限".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Manifest;
    use flate2::{Compression, write::GzEncoder};
    use std::fs;
    fn archive(names: &[(&str, &str)], link: bool) -> Vec<u8> {
        let mut a = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for (key, data) in names {
            let mut h = tar::Header::new_gnu();
            if link {
                h.set_entry_type(tar::EntryType::Symlink);
                h.set_link_name("other").unwrap();
            }
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            a.append_data(&mut h, key, data.as_bytes()).unwrap();
        }
        a.into_inner().unwrap().finish().unwrap()
    }
    fn check(bytes: &[u8]) -> Result<()> {
        let sandbox = tempfile::tempdir().unwrap();
        let files = Manifest::from([
            (
                "bin/codex.exe".into(),
                hex::encode(Sha256::digest("一号程序")),
            ),
            (
                "codex-package.json".into(),
                hex::encode(Sha256::digest("清单")),
            ),
        ]);
        let mut dest = Builder::new(sandbox.path(), &files);
        read(bytes, &mut dest, Selection::Fixed)?;
        assert_eq!(
            fs::read_to_string(sandbox.path().join("bin/codex.exe")).unwrap(),
            "一号程序"
        );
        assert_eq!(dest.done.len(), 2);
        assert_eq!(fs::read_dir(sandbox.path()).unwrap().count(), 2);
        Ok(())
    }
    #[test]
    fn compressed_layouts() {
        for base in [
            "",
            "codex-x86_64-pc-windows-msvc/",
            "package/vendor/x86_64-pc-windows-msvc/",
        ] {
            let bytes = archive(
                &[
                    ("package/README.md", "不发布"),
                    (&(base.to_owned() + "bin/codex.exe"), "一号程序"),
                    (&(base.to_owned() + "codex-package.json"), "清单"),
                    ("otherbin/codex.exe", "不能命中部分路径"),
                ],
                false,
            );
            check(&bytes).unwrap();
            assert!(check(&bytes[..bytes.len() - 4]).is_err());
        }
    }
    #[test]
    fn secondary_never_replaces_primary_program() {
        let sandbox = tempfile::tempdir().unwrap();
        let blob = "一号程序";
        let files = Manifest::from([
            (
                "bin/codex.exe".to_owned(),
                hex::encode(Sha256::digest(blob)),
            ),
            (HEADER.to_owned(), hex::encode(Sha256::digest("清单"))),
        ]);
        let mut stage = Builder::new(sandbox.path(), &files);
        stage
            .install("bin/codex.exe", &mut blob.as_bytes(), blob.len() as u64)
            .unwrap();
        let invalid = archive(&[("bin/codex.exe", "不同的程序"), (HEADER, "清单")], false);
        assert!(read(invalid.as_slice(), &mut stage, Selection::Header).is_err());
        assert!(!sandbox.path().join(HEADER).exists());
        let correct = archive(&[("bin/codex.exe", blob), (HEADER, "清单")], false);
        read(correct.as_slice(), &mut stage, Selection::Header).unwrap();
        assert_eq!(
            fs::read_to_string(sandbox.path().join("bin/codex.exe")).unwrap(),
            blob
        );
        assert_eq!(
            fs::read_to_string(sandbox.path().join(HEADER)).unwrap(),
            "清单"
        );
        let wrong = archive(&[(HEADER, "错误的独立清单")], false);
        assert!(read(wrong.as_slice(), &mut stage, Selection::Runtime).is_err());
    }

    #[test]
    fn malformed_or_duplicate() {
        let item = ("bin/codex.exe", "一号程序");
        assert!(check(&archive(&[item, item], false)).is_err());
        assert!(
            check(&archive(
                &[item, ("other/codex-package.json", "清单")],
                false
            ))
            .is_err()
        );
        assert!(check(&archive(&[("bin/codex.exe", "其他内容")], false)).is_err());
        assert!(check(&archive(&[("bin/codex.exe", "")], true)).is_err());
        for p in [
            "../bin/codex.exe",
            "x/../../evil",
            "C:/bin/codex.exe",
            "/absolute",
            "a\\b",
            "a/aux.txt",
            "a///b",
            "a:file",
            "file.",
        ] {
            assert!(name(p, false).is_err(), "{p}");
        }
        assert_eq!(name("././bin/codex.exe", false).unwrap(), "bin/codex.exe");
    }
}
