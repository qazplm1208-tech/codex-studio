//! 内存固定本次使用的补丁内容，确保正放、反放和完整树应用的是同一串字节。
use crate::source::{checked_child, digest, git, objects, regular, source_name, write_new};
use crate::{Manifest, Result};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub struct Patch {
    name: String,
    bytes: Vec<u8>,
}

fn paths(text: &str) -> Result<Vec<(String, bool)>> {
    let mut names = Vec::new();
    let mut iter = text.lines().peekable();
    while let Some(line) = iter.next() {
        let Some(header) = line.strip_prefix("diff --git a/") else {
            if names.is_empty() && !line.is_empty() {
                return Err("补丁的文件头无效".into());
            }
            continue;
        };
        let (from, to) = header
            .split_once(" b/")
            .ok_or("补丁必须包含完整的相对路径")?;
        source_name(to)?;
        if from != to {
            return Err("补丁不允许重命名或移动原始文件".into());
        }
        let mut add = false;
        let origin = loop {
            let data = iter.next().ok_or("补丁缺少原始路径")?;
            if data == "new file mode 100644" {
                add = true;
                continue;
            }
            if data.starts_with("index ") {
                continue;
            }
            break data
                .strip_prefix("--- ")
                .ok_or("补丁包含无法核对的文件属性")?;
        };
        let output = iter
            .next()
            .and_then(|s| s.strip_prefix("+++ b/"))
            .ok_or("补丁缺少新文件路径")?;
        if !iter.peek().is_some_and(|s| s.starts_with("@@ "))
            || output != to
            || (add && origin != "/dev/null")
            || (!add && origin.strip_prefix("a/") != Some(from))
        {
            return Err("补丁的来源、输出路径或新增标记不一致".into());
        }
        names.push((to.to_owned(), add));
    }
    if names.is_empty() {
        return Err("补丁未声明需要核对的文件".into());
    }
    Ok(names)
}

impl Patch {
    pub fn apply(&self, tree: &Path, reverse: bool, check: bool) -> Result<()> {
        let mut args = vec!["apply", "--whitespace=nowarn"];
        if check {
            args.push("--check")
        }
        if reverse {
            args.push("--reverse")
        }
        args.push("-");
        git(tree, &args, Some(&self.bytes)).map_err(|error| {
            let action = if check {
                "预检"
            } else if reverse {
                "反向恢复"
            } else {
                "正向应用"
            };
            format!("{} {action}失败。{error}", self.name)
        })?;
        Ok(())
    }
}

pub fn verify(
    root: &Path,
    src: &Path,
    scratch: &Path,
    list: &[&str],
) -> Result<(Vec<Patch>, Manifest)> {
    fs::create_dir(scratch).map_err(|_| "无法创建补丁验收临时仓库")?;
    git(
        scratch,
        &["init", "--quiet", "-b", "codex/check-patches"],
        None,
    )?;
    let repo = checked_child(root, "patches")?;
    let mut inputs = Vec::new();
    let mut touched = BTreeMap::new();
    for name in list {
        let file = repo.join(name);
        regular(&file)?;
        let raw = fs::read(&file).map_err(|_| format!("无法读取补丁 {name}"))?;
        let text = std::str::from_utf8(&raw).map_err(|_| format!("补丁 {name} 不是 UTF-8"))?;
        let lines = text.replace("\r\n", "\n");
        for (path, add) in paths(&lines).map_err(|e| format!("补丁 {name} 错误：{e}"))? {
            if add && touched.contains_key(&path) {
                return Err(format!("补丁 {name} 重复新增：{path}"));
            }
            touched.entry(path).or_insert(add);
        }
        inputs.push(Patch {
            name: (*name).to_owned(),
            bytes: lines.into_bytes(),
        });
    }
    let expected: Vec<_> = touched
        .iter()
        .filter(|(_, add)| !**add)
        .map(|(k, _)| k.as_str())
        .collect();
    let original = objects(src, &expected)?;
    for (name, bytes) in &original {
        write_new(&scratch.join(name), bytes)?
    }
    for p in &inputs {
        p.apply(scratch, false, true)?;
        p.apply(scratch, false, false)?;
    }
    let mut manifest = BTreeMap::new();
    for name in touched.keys() {
        manifest.insert(name.clone(), digest(&scratch.join(name))?);
    }
    for p in inputs.iter().rev() {
        p.apply(scratch, true, false)?;
    }
    for (name, added) in touched {
        let file = scratch.join(&name);
        if added {
            match fs::symlink_metadata(file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                _ => return Err(format!("反向重放后仍有新文件残留：{name}")),
            }
        } else {
            regular(&file)?;
            let bytes = fs::read(file).map_err(|_| "无法读取反向重放结果")?;
            if original.get(&name) != Some(&bytes) {
                return Err(format!("反向重放后的内容与原件不一致：{name}"));
            }
        }
    }
    Ok((inputs, manifest))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headers() {
        let sample = "diff --git a/codex-rs/test.rs b/codex-rs/test.rs\nnew file mode 100644\n--- /dev/null\n+++ b/codex-rs/test.rs\n@@ -0,0 +1,1 @@\n+abc\n";
        assert_eq!(
            paths(sample).unwrap(),
            vec![("codex-rs/test.rs".to_owned(), true)]
        );
        for invalid in [
            sample.replace("+++ b/codex-rs/test.rs", "+++ b/other.rs"),
            sample.replace("test.rs", "../test.rs"),
            sample.replace("100644", "120000"),
            sample.replace("new file mode 100644\n", ""),
        ] {
            assert!(paths(&invalid).is_err());
        }
    }
}
