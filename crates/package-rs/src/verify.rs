//! 使用独立 7-Zip 执行数据流测试和全包解压，逐文件与准备清单核对。
use super::*;
use std::{
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};

fn files(dir: &Path) -> Result<BTreeSet<String>> {
    folder(dir)?;
    let mut todo = vec![dir.to_path_buf()];
    let mut set = BTreeSet::new();
    while let Some(root) = todo.pop() {
        for item in fs::read_dir(&root).map_err(|_| "不能遍历暂存文件。")? {
            let path = item.map_err(|_| "无法读取暂存项目。")?.path();
            let metadata = fs::symlink_metadata(&path).map_err(|_| "读取文件属性失败。")?;
            check(
                metadata.file_attributes() & REPARSE == 0,
                "暂存目录包含链接。",
            )?;
            check(path.starts_with(dir), "文件路径超出暂存目录。")?;
            if metadata.is_dir() {
                todo.push(path);
            } else {
                check(metadata.is_file(), "发现未知类型的暂存项目。")?;
                let rel = path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_str()
                    .ok_or("文件名编码无效。")?
                    .replace('\\', "/");
                check(set.insert(rel), "暂存目录中有重复文件。")?;
            }
        }
    }
    Ok(set)
}

fn command(seven: &Path) -> Command {
    let mut cmd = Command::new(seven);
    cmd.creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null());
    cmd
}

fn archive_members(seven: &Path, installer: &Path) -> Result<BTreeSet<String>> {
    let listing = command(seven)
        .stdout(Stdio::piped())
        .args(["l", "-tzip", "-slt", "-sccUTF-8"])
        .arg(installer)
        .output()
        .map_err(|_| "无法运行 7-Zip。")?;
    check(listing.status.success(), "安装器的归档目录不可读。")?;
    let text = String::from_utf8(listing.stdout).map_err(|_| "无法解码 7-Zip 归档目录。")?;
    let mut actual = BTreeSet::new();
    for name in text
        .lines()
        .filter_map(|s| s.strip_prefix("Path = "))
        .skip(1)
    {
        let normalized = name.replace('\\', "/");
        check(actual.insert(normalized), "安装器中出现重复条目。")?;
    }
    Ok(actual)
}

pub(super) struct Temp {
    root: PathBuf,
    pub(super) dir: PathBuf,
}

impl Temp {
    pub(super) fn prepare(stage: &Path) -> Result<Self> {
        let root = stage.parent().ok_or("无效的独立校验位置。")?;
        folder(root)?;
        let dir = root.join(format!("studio-verify-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir(&dir).map_err(|_| "创建验证目录失败。")?;
        Ok(Self {
            root: root.to_path_buf(),
            dir,
        })
    }

    pub(super) fn empty(&self) -> Result<()> {
        folder(&self.dir)?;
        let path = fs::canonicalize(&self.dir).map_err(|_| "无法解析临时目录。")?;
        let expected = fs::canonicalize(&self.root).map_err(|_| "无法解析验证根目录。")?;
        check(
            path.parent() == Some(&expected)
                && path.file_name() == self.dir.file_name()
                && self
                    .dir
                    .file_name()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.strip_prefix("studio-verify-"))
                    .is_some_and(|s| s.len() == 32 && s.bytes().all(|v| v.is_ascii_hexdigit())),
            "验证目录与本次创建位置不符，保留现状。",
        )?;
        let names = files(&self.dir)?;
        let mut parents = BTreeSet::<PathBuf>::new();
        for name in names {
            let path = self.dir.join(&name);
            check(
                path.starts_with(&self.dir) && !name.split('/').any(|v| v == "." || v == ".."),
                "校验文件不在临时目录内。",
            )?;
            let mut parent = path.parent().ok_or("缺少临时文件所在目录。")?;
            while parent != self.dir && parent.starts_with(&self.dir) {
                parents.insert(parent.to_path_buf());
                parent = parent.parent().ok_or("临时目录边界无效。")?;
            }
            fs::remove_file(path).map_err(|_| "移除本次解压文件失败。")?;
        }
        for p in parents.into_iter().rev() {
            fs::remove_dir(p).map_err(|_| "清理验证目录失败。")?;
        }
        fs::remove_dir(&self.dir).map_err(|_| "无法移除空验证目录。".into())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if self.dir.exists() {
            let _ = self.empty();
        }
    }
}

pub(super) fn validate_manifest(plan: &Plan, stage: &Path) -> Result<Manifest> {
    let index = stage.join("payload.json");
    let summary = bytes(&stage.join("payload.sha256"))?;
    let claimed = std::str::from_utf8(&summary)
        .map_err(|_| "无法读取安装清单摘要。")?
        .trim();
    check(
        valid_digest(claimed) && digest(&index)? == claimed,
        "安装清单在生成后已改变。",
    )?;
    let host = stage.join("SetupHost.exe");
    pe_x64(&host)?;
    let scan = privacy::Check::new()?;
    scan.file(&host)?;
    let host_bytes = bytes(&host)?;
    check(
        host_bytes
            .windows(claimed.len())
            .any(|w| w == claimed.as_bytes()),
        "安装助手与当前载荷摘要未绑定。",
    )?;
    let manifest: Manifest = json(&index)?;
    check(
        manifest.version == plan.version && manifest.pins == plan.fixed.pins,
        "清单的版本或固定程序覆盖关系不符。",
    )?;
    check(
        manifest.files.keys().cloned().collect::<BTreeSet<_>>() == plan.required,
        "安装清单包含未授权文件或缺少程序组件。",
    )?;
    let payload = stage.join("payload");
    check(
        files(&payload)? == plan.required,
        "暂存目录与发行文件白名单不一致。",
    )?;
    // 清单只能证明文件没有在打包后被改写。还需重算随附文档，避免新版向导带着旧版下载链接。
    for name in DOCS {
        let expected = prepare::document(plan, name)?;
        check(
            manifest.files.get(name) == Some(&format!("{:x}", Sha256::digest(expected.as_bytes()))),
            &format!("随包文档与发行源码不一致，请重新生成载荷：{name}"),
        )?;
    }
    for (name, expected) in &plan.fixed.files {
        check(
            manifest.files.get(&format!("engine/{name}")) == Some(expected),
            "安装清单中的固定引擎不匹配。",
        )?;
    }
    for (name, expected) in &manifest.files {
        // 只检查本机编译的可执行程序。官方固定文件由独立白名单和逐文件摘要约束。
        if name.ends_with(".exe")
            && !name
                .strip_prefix("engine/")
                .is_some_and(|k| plan.fixed.files.contains_key(k))
        {
            scan.file(&payload.join(name))?;
        }
        check(
            allowed(name) && valid_digest(expected) && digest(&payload.join(name))? == *expected,
            &format!("暂存载荷已改变：{name}"),
        )?;
    }
    let package: Value = json(&payload.join(APP).join("package.json"))?;
    check(
        package["version"] == plan.version,
        "安装包与启动器版本不一致。",
    )?;
    let helpers: Value = json(&payload.join(APP).join("native-files.json"))?;
    check(
        helpers["files"]
            .as_object()
            .is_some_and(|m| m.len() == BINARIES.len()),
        "原生辅助程序数量错误。",
    )?;
    for name in BINARIES {
        check(
            helpers["files"][name] == manifest.files[&format!("{APP}/{name}")],
            "辅助程序校验值不匹配。",
        )?;
    }
    for (exe, short) in SERVICES {
        let data = bytes(&payload.join(APP).join(format!("compact/{short}.sha256")))?;
        check(
            std::str::from_utf8(&data)
                .is_ok_and(|s| s.trim() == manifest.files[&format!("engine/bin/{exe}")]),
            "专用服务摘要不符。",
        )?;
    }
    Ok(manifest)
}

pub(super) fn run(plan: &Plan, args: &Input) -> Result<()> {
    let stage = &args["--stage"];
    let installer = &args["--installer"];
    let seven = &args["--sevenzip"];
    folder(stage)?;
    let _lock = plain(installer)?;
    let _verify = plain(seven)?;
    let label = format!("Codex-Studio-Setup-{}-x64.exe", plan.version);
    check(
        installer.file_name().and_then(|v| v.to_str()) == Some(label.as_str()),
        "安装器文件名与版本号不匹配。",
    )?;
    let manifest = validate_manifest(plan, stage)?;
    let before = digest(installer)?;
    let members = bundle::names(&manifest);
    let stub = bundle::bound_stub(stage)?;
    bundle::structure(installer, &stub, &members)?;
    let expected = members.into_iter().collect::<BTreeSet<_>>();
    check(
        archive_members(seven, installer)? == expected,
        "归档目录或附带组件不符合发布白名单。",
    )?;
    let valid = command(seven)
        .args(["t", "-tzip", "-bd", "-bb0"])
        .arg(installer)
        .status()
        .map_err(|_| "无法调用 7-Zip 校验数据流。")?;
    check(valid.success(), "安装器数据流校验未通过，禁止上传。")?;
    let temp = Temp::prepare(stage)?;
    let extracted = command(seven)
        .args(["x", "-tzip", "-y", "-bd", "-bb0"])
        .arg(format!("-o{}", temp.dir.display()))
        .arg(installer)
        .status()
        .map_err(|_| "无法调用 7-Zip 进行独立解压。")?;
    check(extracted.success(), "安装器完整解压失败，禁止上传。")?;
    check(
        files(&temp.dir)? == expected,
        "解压后文件清单与预期不一致。",
    )?;
    let plugin = &temp.dir;
    for x in ["SetupHost.exe", "payload.json"] {
        check(
            digest(&plugin.join(x))? == digest(&stage.join(x))?,
            "嵌入的清单或安全助手已变化。",
        )?;
    }
    for (path, expected) in &manifest.files {
        check(
            digest(&plugin.join("payload").join(path))? == *expected,
            &format!("独立解压后校验失败：{path}"),
        )?;
    }
    check(
        before == digest(installer)?,
        "校验期间安装器发生变化，禁止上传。",
    )?;
    temp.empty()?;
    println!(
        "安装包核验通过：共 {} 个载荷文件，固定引擎 {} 项；未携带 MSIX、官方窗口包或 Skydive。",
        manifest.files.len(),
        plan.fixed.files.len()
    );
    println!("SHA-256：{before}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "只验证明确指定的合成载荷目录，不生成或运行安装程序"]
    fn verify_fixture_path() {
        let root = PathBuf::from(env::var_os("STUDIO_QA_REPO").unwrap());
        let stage = PathBuf::from(env::var_os("STUDIO_QA_STAGE").unwrap());
        let plan = Plan::from(root).unwrap();
        let v = validate_manifest(&plan, &stage).unwrap();
        assert_eq!(v.files.len(), plan.required.len());
        assert_eq!(v.pins.len(), 6);
        assert!(v.files.keys().all(|entry| allowed(entry)));
        println!(
            "合成载荷与绑定的程序校验通过，共 {} 个文件。",
            v.files.len()
        );
    }
}
