//! 生成固定载荷树与可嵌入 Rust 安装助手的清单摘要。不包含官方 GUI 和用户目录。
use super::*;
use std::{collections::btree_map::Entry, io};

struct Builder<'a> {
    plan: &'a Plan,
    payload: PathBuf,
    entries: BTreeMap<String, String>,
    total: u64,
}

impl Builder<'_> {
    fn reserve(&mut self, name: &str) -> Result<PathBuf> {
        check(
            self.plan.required.contains(name) && allowed(name),
            "出现不在发行白名单内的目标。",
        )?;
        match self.entries.entry(name.to_owned()) {
            Entry::Vacant(v) => {
                v.insert(String::new());
            }
            Entry::Occupied(_) => return Err("打包文件名重复。".into()),
        }
        let file = self.payload.join(name);
        let dir = file.parent().ok_or("无法创建父目录。")?;
        ensure_folder(dir)?;
        Ok(file)
    }

    fn finish(&mut self, name: &str, path: &Path, expected: &str) -> Result<()> {
        let actual = digest(path)?;
        check(actual == expected, "暂存文件与源文件的完整性校验不一致。")?;
        let size = plain(path)?
            .metadata()
            .map_err(|_| "无法核对载荷大小。")?
            .len();
        self.total = self.total.checked_add(size).ok_or("载荷体积异常。")?;
        self.entries.insert(name.to_owned(), actual);
        Ok(())
    }

    fn copy(&mut self, name: &str, source: &Path, expected: Option<&str>) -> Result<()> {
        let file = self.reserve(name)?;
        let mut src = plain(source)?;
        if expected.is_none() && name.to_ascii_lowercase().ends_with(".exe") {
            pe_x64(source)?;
        }
        let required = if let Some(hash) = expected {
            hash.to_owned()
        } else {
            digest(source)?
        };
        let mut output = File::create_new(&file).map_err(|_| "无法创建载荷文件。")?;
        io::copy(&mut src, &mut output).map_err(|_| "复制载荷失败，请检查磁盘空间。")?;
        drop(output);
        self.finish(name, &file, &required)
    }

    fn data(&mut self, name: &str, content: &[u8]) -> Result<()> {
        let file = self.reserve(name)?;
        write_new(&file, content)?;
        self.finish(name, &file, &format!("{:x}", Sha256::digest(content)))
    }
}

fn release_link(plan: &Plan, name: &str, value: &str) -> Result<String> {
    if value.starts_with("https://")
        || value.starts_with("http://")
        || value.starts_with('#')
        || value.starts_with("mailto:")
    {
        return Ok(value.to_owned());
    }
    let (path, anchor) = value
        .split_once('#')
        .map_or((value, ""), |(p, _)| (p, &value[p.len()..]));
    check(
        !path.is_empty() && !path.contains([':', '\\']) && !path.starts_with('/'),
        "文档链接不是有效的相对路径。",
    )?;
    let mut components: Vec<_> = name.split('/').collect();
    components.pop();
    for part in path.split('/') {
        match part {
            "" | "." => (),
            ".." => {
                components.pop().ok_or("文档目标超出仓库。")?;
            }
            _ => components.push(part),
        }
    }
    let relative = components.join("/");
    let canonical = fs::canonicalize(&plan.root).map_err(|_| "无法解析源码目录。")?;
    let target = fs::canonicalize(plan.root.join(&relative))
        .map_err(|_| format!("文档链接无效：{name} → {relative}"))?;
    check(target.starts_with(&canonical), "文档目标超出源码目录。")?;
    if plan.required.contains(&relative) {
        return Ok(value.to_owned());
    }
    let kind = if target.is_dir() { "tree" } else { "blob" };
    Ok(format!(
        "https://github.com/qazplm1208-tech/codex-studio/{kind}/v{}/{relative}{anchor}",
        plan.version
    ))
}

pub(super) fn document(plan: &Plan, name: &str) -> Result<String> {
    let data = bytes(&plan.root.join(name))?;
    let body = std::str::from_utf8(data.strip_prefix(&[239, 187, 191]).unwrap_or(&data))
        .map_err(|_| "文档需要 UTF-8 编码。")?;
    let mut out = String::new();
    let mut rest = body;
    while let Some((before, after)) = rest.split_once("](") {
        out.push_str(before);
        out.push_str("](");
        let Some((url, tail)) = after.split_once(')') else {
            rest = after;
            break;
        };
        out.push_str(&release_link(plan, name, url)?);
        out.push(')');
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}

pub(crate) fn run(plan: &Plan, values: &Input) -> Result<()> {
    let stage = &values["--output"];
    let engine = &values["--engine"];
    let binaries = &values["--binaries"];
    folder(engine)?;
    folder(binaries)?;
    check(
        !stage.join("payload").exists()
            && !stage.join("payload.json").exists()
            && !stage.join("payload.sha256").exists(),
        "指定目录已经包含载荷，请改用新的构建目录。",
    )?;
    ensure_folder(stage)?;
    let payload = stage.join("payload");
    fs::create_dir(&payload).map_err(|_| "建立载荷目录失败。")?;
    let mut builder = Builder {
        plan,
        payload,
        entries: BTreeMap::new(),
        total: 0,
    };
    for (rel, hash) in &plan.fixed.files {
        builder.copy(&format!("engine/{rel}"), &engine.join(rel), Some(hash))?;
    }
    for (bin, k) in SERVICES {
        let rel = format!("engine/bin/{bin}");
        builder.copy(&rel, &binaries.join(bin), None)?;
        let digest = format!("{}\n", builder.entries[&rel]);
        builder.data(&format!("{APP}/compact/{k}.sha256"), digest.as_bytes())?;
    }
    builder.copy(LAUNCHER, &binaries.join("StudioLauncher.exe"), None)?;
    let mut helpers = BTreeMap::new();
    for name in BINARIES {
        let rel = format!("{APP}/{name}");
        builder.copy(&rel, &binaries.join(name), None)?;
        helpers.insert(name, builder.entries[&rel].clone());
    }
    builder.data(
        &format!("{APP}/native-files.json"),
        &encode(&serde_json::json!({"files":helpers}))?,
    )?;
    for rel in UI_FILES {
        let name = format!("{APP}/{rel}");
        builder.copy(&name, &plan.root.join(&name), None)?;
    }
    builder.copy(CONFIG, &plan.root.join(CONFIG), None)?;
    for name in DOCS {
        builder.data(name, document(plan, name)?.as_bytes())?;
    }
    for (source, name) in NOTICE {
        builder.copy(name, &plan.root.join(source), None)?;
    }
    if plan.required.contains("LICENSE") {
        builder.copy("LICENSE", &plan.root.join("LICENSE"), None)?;
    }
    check(
        builder.entries.keys().cloned().collect::<BTreeSet<_>>() == plan.required,
        "白名单与实际载荷不一致。",
    )?;
    let payload = Manifest {
        version: plan.version.clone(),
        files: builder.entries,
        pins: plan.fixed.pins.clone(),
    };
    let index = stage.join("payload.json");
    let data = encode(&payload)?;
    write_new(&index, &data)?;
    let stamp = digest(&index)?;
    check(
        stamp == format!("{:x}", Sha256::digest(&data)),
        "写回清单后摘要不匹配。",
    )?;
    write_new(
        &stage.join("payload.sha256"),
        format!("{stamp}\n").as_bytes(),
    )?;
    println!(
        "已生成 {} 个文件，共 {} 字节。不包含商店原包和官方窗口。",
        payload.files.len(),
        builder.total
    );
    println!("安装清单 SHA-256：{stamp}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchored_docs_with_unicode() {
        let root = env::temp_dir().join(format!("文档 暂存-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("docs")).unwrap();
        fs::create_dir(root.join("src")).unwrap();
        let required = BTreeSet::from(["docs/usage.md".to_owned()]);
        let plan = Plan {
            root: root.clone(),
            version: "0.177.4-c8".to_string(),
            fixed: serde_json::from_slice(FIXED).unwrap(),
            required,
        };
        let a = root.join("src").join("demo.rs");
        let b = root.join("docs").join("usage.md");
        fs::write(&a, b"x").unwrap();
        fs::write(&b, b"markdown").unwrap();
        assert_eq!(
            release_link(&plan, "docs/usage.md", "../src/demo.rs#L1").unwrap(),
            "https://github.com/qazplm1208-tech/codex-studio/blob/v0.177.4-c8/src/demo.rs#L1"
        );
        assert_eq!(
            release_link(&plan, "README.md", "docs/usage.md#使用方法").unwrap(),
            "docs/usage.md#使用方法"
        );
        assert_eq!(release_link(&plan, "README.md", "#入门").unwrap(), "#入门");
        for link in ["../../extra.md", "D:/extra.md", "missing.md", "file:///tmp"] {
            assert!(release_link(&plan, "docs/usage.md", link).is_err());
        }
        fs::remove_file(&a).unwrap();
        fs::remove_file(&b).unwrap();
        fs::remove_dir(root.join("src")).unwrap();
        fs::remove_dir(root.join("docs")).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
