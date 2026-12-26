//! 离线准备固定版本的 Windows 引擎。归档只是一段输入流，文件目标只来自固定清单。
//! 先验证官方压缩包，再逐个核对 46 个文件，最后一次性发布同卷的全新目录。
use crate::{
    Manifest, Result,
    source::{self, component},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::windows::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::path::{Component, Path, PathBuf, Prefix};
use tempfile::NamedTempFile;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, GetFileInformationByHandle, MoveFileW,
};

mod archive;

const PACKAGE: &str = "codex-package-x86_64-pc-windows-msvc.tar.gz";
const PACKAGE_HASH: &str = "16e5d6075f1df947e1df994eef322f18b5fadba095ea61ad60b70d4553c8526a";
const NPM: &str = "codex-npm-win32-x64-0.177.4.tgz";
const NPM_HASH: &str = "1974a4c0f4d21b92f01a957c4f98b638abf82c98232c66830743048e4dcbffb1";
const SERVICE_ASSET: &str = "codex-windows-sandbox-service-x86_64-pc-windows-msvc.exe";
const SERVICE_HASH: &str = "cf4ccbf91524bbaac02470655cee08a6fadb04af9059813fe680feb709fca37e";
const SERVICE: &str = "codex-resources/codex-windows-sandbox-service.exe";
// pin.json 的 files 按键排序、无多余空格的 UTF-8 JSON 摘要。允许原清单缩进和换行不同。
const FILES_HASH: &str = "c0fb5f8dd80c6af16829fddc7cf1483ef13351af2f2678a036b619b25cd709cd";
const EXPECTED_COUNT: usize = 46;
const EXPECTED_SIZE: u64 = 550211242;
const LIMIT: u64 = 768 * 1024 * 1024;
const FILE_LIMIT: u64 = 512 * 1024 * 1024;
const NEED_SERVICE: &str = "缺少固定的 Windows 沙箱服务，请用 --service 指定同版本的官方 .exe。";

fn absolute(input: &Path) -> Result<PathBuf> {
    let path = std::path::absolute(input).map_err(|_| "无法解析引擎路径")?;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err("需要本机盘符路径".into());
    };
    if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
        return Err("离线准备仅接受本机盘符路径".into());
    }
    for part in path.components() {
        match part {
            Component::Normal(n) => component(n.to_str().ok_or("路径名称编码无效")?)?,
            Component::CurDir | Component::ParentDir => {
                return Err("路径中存在未解析的相对目录".into());
            }
            _ => {}
        }
    }
    for dir in path.ancestors() {
        match fs::symlink_metadata(dir) {
            Ok(m) if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
                return Err("输入、输出或其上级目录不能是链接或重解析点".into());
            }
            Ok(m) if dir != path && !m.is_dir() => return Err("上级路径不是目录".into()),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err("检查本机路径失败".into()),
        }
    }
    Ok(path)
}

pub fn directory(p: &Path) -> Result<PathBuf> {
    source::directory(&absolute(p)?)
}

fn input_file(p: &Path) -> Result<File> {
    let path = absolute(p)?;
    source::regular(&path)?;
    // 在同一只读句柄上验证与解析，期间禁止把文件替换成另一个内容或链接。
    let f = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| "输入文件不可读取或正在被修改")?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // 文件句柄由 f 持有，结构体在整个调用期间可写。
    let ok = unsafe { GetFileInformationByHandle(f.as_raw_handle().cast(), &mut info) };
    if ok == 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || info.nNumberOfLinks != 1
    {
        return Err("拒绝使用链接、硬链接或身份无法确认的引擎文件".into());
    }
    Ok(f)
}

pub fn json_file(p: &Path) -> Result<Value> {
    let mut bytes = Vec::new();
    input_file(p)?
        .take(128 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取固定清单失败")?;
    if bytes.len() > 128 * 1024 {
        return Err("固定版本清单过长".into());
    }
    serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
        .map_err(|_| "固定版本清单格式无效".into())
}

fn files(root: &Path, metadata: &Value) -> Result<Manifest> {
    if metadata["platform"] != "win32-x64" {
        return Err("本机引擎清单的平台不匹配".into());
    }
    for (name, hash) in [
        (PACKAGE, PACKAGE_HASH),
        (NPM, NPM_HASH),
        (SERVICE_ASSET, SERVICE_HASH),
    ] {
        if metadata["assets"][name]["sha256"] != hash {
            return Err(format!("官方文件的固定 SHA-256 不符：{name}"));
        }
    }
    let pin = json_file(&root.join("desktop/resources/app/pin.json"))?;
    let table: Manifest =
        serde_json::from_value(pin["files"].clone()).map_err(|_| "固定文件清单不正确")?;
    let canonical = serde_json::to_vec(&table).map_err(|_| "无法校验固定文件清单")?;
    if pin["version"] != "0.177.4"
        || table.len() != EXPECTED_COUNT
        || hex::encode(Sha256::digest(canonical)) != FILES_HASH
        || table.get(SERVICE).is_none_or(|value| value != SERVICE_HASH)
    {
        return Err("引擎清单与 0.177.4 的 46 个固定文件不一致".into());
    }
    let pins = pin["pins"]
        .as_object()
        .filter(|v| v.len() == 6)
        .ok_or("固定程序别名清单不完整")?;
    for (alias, entry) in pins {
        let key = entry["p"].as_str().ok_or("固定程序的相对路径无效")?;
        if key.rsplit('/').next() != Some(alias.as_str())
            || table.get(key).is_none_or(|d| entry["sha"] != *d)
        {
            return Err("程序别名与固定文件清单不符".into());
        }
    }
    for key in table.keys() {
        for part in key.split('/') {
            component(part)?
        }
    }
    Ok(table)
}

fn verify_file(file: &mut File, want: &str) -> Result<()> {
    let mut hash = Sha256::new();
    let size = file.metadata().map_err(|_| "读取引擎输入长度失败")?.len();
    if size == 0 || size > LIMIT {
        return Err("官方输入文件的长度异常".into());
    }
    let read = io::copy(file, &mut hash).map_err(|_| "读取引擎源文件失败")?;
    if read != size || hex::encode(hash.finalize()) != want {
        return Err("输入文件与官方 0.177.4 的 SHA-256 不符，未生成输出。".into());
    }
    file.rewind().map_err(|_| "官方引擎归档无法回读".into())
}

fn fresh_destination(dest: &Path, source_dir: Option<&Path>) -> Result<PathBuf> {
    let target = absolute(dest)?;
    match fs::symlink_metadata(&target) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        _ => return Err("目标已存在或不可检查；请指定一个全新目录".into()),
    }
    let mut top = target.as_path();
    let mut tail = Vec::new();
    while !top.try_exists().map_err(|_| "检查输出目录失败")? {
        tail.push(top.file_name().ok_or("输出目录名称不正确")?);
        top = top.parent().ok_or("输出位置没有可访问的上级目录")?;
    }
    // 先正规化最近的现有祖先，避免短文件名或大小写变化绕过输入目录检查。
    let mut out = directory(top)?;
    for part in tail.into_iter().rev() {
        out.push(part)
    }
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
            + "\\"
    };
    if source_dir.is_some_and(|s| norm(&out).starts_with(&norm(s))) {
        return Err("引擎输出不能位于输入目录内部".into());
    }
    Ok(out)
}

struct Builder<'a> {
    stage: &'a Path,
    files: &'a Manifest,
    done: BTreeSet<String>,
    bytes: u64,
    buffer: Vec<u8>,
}

impl<'a> Builder<'a> {
    fn new(stage: &'a Path, files: &'a Manifest) -> Self {
        Self {
            stage,
            files,
            done: BTreeSet::new(),
            bytes: 0,
            buffer: vec![0; 512 * 1024],
        }
    }
    fn install(&mut self, key: &str, src: &mut dyn Read, length: u64) -> Result<()> {
        // 目标始终使用内置摘要已确认的清单键，不接收归档提供的文件系统路径。
        let (name, want) = self
            .files
            .get_key_value(key)
            .ok_or("不允许将清单外文件复制到引擎")?;
        if !self.done.insert(name.to_owned()) {
            return Err(format!("引擎清单文件重复：{name}"));
        }
        if length == 0 || length > FILE_LIMIT || self.bytes + length > LIMIT {
            return Err("固定文件声明长度不正确".into());
        }
        let mut temp = NamedTempFile::new_in(self.stage).map_err(|_| "无法建立引擎暂存文件")?;
        let mut hasher = Sha256::new();
        let mut n = 0;
        loop {
            let got = src
                .read(&mut self.buffer)
                .map_err(|_| "读取官方引擎内容失败")?;
            if got == 0 {
                break;
            }
            n += got as u64;
            if n > length {
                return Err("输入文件比声明长度更长".into());
            }
            hasher.update(&self.buffer[..got]);
            temp.write_all(&self.buffer[..got])
                .map_err(|_| "写入暂存数据失败，请检查可用空间")?;
        }
        if n != length || hex::encode(hasher.finalize()) != *want {
            if name == "codex-package.json" {
                return Err(format!(
                    "codex-package.json 的 SHA-256 与固定版不同。请直接使用 --engine-source {NPM} 和对应的 --service，不要手工修改文件。"
                ));
            }
            return Err(format!("引擎内容或 SHA-256 不符：{name}"));
        }
        temp.as_file().sync_all().map_err(|_| "引擎文件落盘失败")?;
        let path = self.stage.join(name);
        let parent = path.parent().ok_or("引擎相对路径无效")?;
        fs::create_dir_all(parent).map_err(|_| "创建引擎子目录失败")?;
        directory(parent)?;
        temp.persist_noclobber(path)
            .map_err(|_| format!("发布暂存文件失败：{name}"))?;
        self.bytes += n;
        Ok(())
    }
    fn install_file(&mut self, key: &str, file: &mut File) -> Result<()> {
        let n = file.metadata().map_err(|_| "无法读取固定文件长度")?.len();
        self.install(key, file, n)
    }
    fn inventory(&self, base: &str) -> Result<usize> {
        let parent = directory(&self.stage.join(base))?;
        let mut count = 0;
        for entry in fs::read_dir(&parent).map_err(|_| "无法读取暂存目录")? {
            let entry = entry.map_err(|_| "暂存目录出现无效条目")?;
            let item = entry
                .file_name()
                .into_string()
                .map_err(|_| "暂存文件名无效")?;
            component(&item)?;
            let key = format!("{base}{item}");
            let kind = entry.file_type().map_err(|_| "无法核验暂存文件类型")?;
            if kind.is_dir()
                && self
                    .files
                    .keys()
                    .any(|f| f.strip_prefix(&key).is_some_and(|s| s.starts_with('/')))
            {
                count += self.inventory(&(key + "/"))?;
            } else if kind.is_file() && self.files.contains_key(&key) {
                count += 1;
            } else {
                return Err("暂存目录中含有未列入清单的文件、目录或链接".into());
            }
        }
        Ok(count)
    }
    fn check(&self) -> Result<()> {
        if !self.done.contains(SERVICE) {
            return Err(NEED_SERVICE.into());
        }
        if self.done.len() != self.files.len() || self.bytes != EXPECTED_SIZE {
            return Err("缺少固定引擎文件，或文件总大小与原版不一致".into());
        }
        if self.inventory("")? != EXPECTED_COUNT {
            return Err("暂存目录中的引擎文件数量不符".into());
        }
        for (name, want) in self.files {
            let mut file = input_file(&self.stage.join(name))?;
            verify_file(&mut file, want).map_err(|_| format!("暂存文件写后验证失败：{name}"))?;
        }
        Ok(())
    }
}

enum Input {
    Plain {
        root: PathBuf,
        entries: Vec<(String, File)>,
    },
    Archive {
        main: File,
        supplement: Option<File>,
    },
}

fn official_package(path: &Path) -> Result<(File, bool)> {
    let leaf = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("无法识别官方压缩包文件名")?
        .to_ascii_lowercase();
    let hash = if leaf.ends_with(".tar.gz") {
        PACKAGE_HASH
    } else if leaf.ends_with(".tgz") {
        NPM_HASH
    } else {
        return Err("仅支持官方固定版本的 .tar.gz、.tgz 或已解压目录".into());
    };
    let mut f = input_file(path)?;
    verify_file(&mut f, hash)?;
    Ok((f, hash == NPM_HASH))
}

fn sandbox_service(path: &Path) -> Result<File> {
    if !path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("exe"))
    {
        return Err(NEED_SERVICE.into());
    }
    let mut service = input_file(path)?;
    verify_file(&mut service, SERVICE_HASH)?;
    Ok(service)
}

fn prepare_input(
    in_path: &Path,
    files: &Manifest,
    standalone: bool,
    supplement: Option<&Path>,
) -> Result<Input> {
    let path = absolute(in_path)?;
    if !path.is_dir() {
        let (main, is_npm) = official_package(&path)?;
        let supplement = match (is_npm, supplement) {
            (true, None) => None,
            (true, Some(_)) => return Err("官方 .tgz 已含固定清单，无需 --supplement。".into()),
            (false, None) => {
                return Err(format!(
                    "官方 .tar.gz 的 codex-package.json 包含额外的 execServer，不符合固定清单。请改用 --engine-source {NPM}，或增加 --supplement {NPM}；两种方式均需提供 --service。"
                ));
            }
            (false, Some(s)) => {
                let (extra, is_npm) = official_package(s)?;
                if !is_npm {
                    return Err(format!("--supplement 必须指定官方 {NPM}"));
                }
                Some(extra)
            }
        };
        if !standalone {
            return Err(NEED_SERVICE.into());
        }
        return Ok(Input::Archive { main, supplement });
    }
    if supplement.is_some() {
        return Err("--supplement 仅可搭配官方 .tar.gz，目录模式请直接提供固定版文件。".into());
    }
    let root = directory(&path)?;
    let mut entries = Vec::new();
    for name in files.keys() {
        if name == SERVICE && standalone {
            continue;
        }
        let src = root.join(name);
        if name == SERVICE && !src.try_exists().map_err(|_| "检查沙箱服务失败")? {
            return Err(NEED_SERVICE.into());
        }
        let open = input_file(&src).map_err(|e| format!("固定文件不可用：{name}。{e}"))?;
        entries.push((name.clone(), open));
    }
    Ok(Input::Plain { root, entries })
}

pub fn prepare(
    root: &Path,
    metadata: &Value,
    src: &Path,
    service: Option<&Path>,
    supplement: Option<&Path>,
    out: &Path,
) -> Result<()> {
    let manifest = files(root, metadata)?;
    let mut extra = service.map(sandbox_service).transpose()?;
    let input = prepare_input(src, &manifest, extra.is_some(), supplement)?;
    let source = match &input {
        Input::Plain { root, .. } => Some(root.as_path()),
        Input::Archive { .. } => None,
    };
    let destination = fresh_destination(out, source)?;
    let parent = destination.parent().ok_or("引擎输出目录无效")?;
    fs::create_dir_all(parent).map_err(|_| "创建目标上级目录失败")?;
    let parent = directory(parent)?;
    if destination.parent() != Some(parent.as_path()) {
        return Err("目标上级目录发生变化，已停止".into());
    }
    let work = tempfile::Builder::new()
        .prefix("studio-engine-")
        .tempdir_in(&parent)
        .map_err(|_| "无法创建独立的引擎暂存目录")?;
    let stage = directory(work.path())?;
    if stage.parent() != Some(parent.as_path()) {
        return Err("暂存目录不在预期位置".into());
    }
    let mut builder = Builder::new(&stage, &manifest);
    match input {
        Input::Plain { entries, .. } => {
            for (name, mut file) in entries {
                builder.install_file(&name, &mut file)?
            }
        }
        Input::Archive {
            main,
            supplement: None,
        } => archive::read(main, &mut builder, archive::Selection::Fixed)?,
        Input::Archive {
            main,
            supplement: Some(npm),
        } => {
            archive::read(main, &mut builder, archive::Selection::Runtime)?;
            archive::read(npm, &mut builder, archive::Selection::Header)?;
            println!(
                "官方 .tar.gz 提供 44 个固定文件；codex-package.json 使用 --supplement 中通过原始 SHA-256 校验的 npm 版本。"
            );
        }
    }
    if !builder.done.contains(SERVICE) {
        builder.install_file(SERVICE, extra.as_mut().ok_or(NEED_SERVICE)?)?;
    }
    builder.check()?;
    if directory(&stage)? != stage
        || directory(&parent)? != parent
        || fs::symlink_metadata(&destination).is_ok()
    {
        return Err("引擎准备期间目录状态已变化，未覆盖现有内容".into());
    }
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let from = wide(&stage);
    let to = wide(&destination);
    // 同卷目录一次性启用。MoveFileW 不替换已存在的路径，即使另一个构建刚刚完成。
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err("新引擎目录无法发布，请检查是否已存在同名目录或正在被占用。".into());
    }
    let _ = work.keep();
    println!(
        "已准备官方 Codex 0.177.4 固定引擎：{} 个文件，{} 字节，逐项 SHA-256 和写后核验均通过。",
        builder.done.len(),
        builder.bytes
    );
    println!("输出：{}", destination.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn untrusted_package_and_service() {
        let test = tempfile::tempdir().unwrap();
        for name in [PACKAGE, NPM, "other.zip", SERVICE_ASSET] {
            let path = test.path().join(name);
            fs::write(&path, "不合格输入").unwrap();
            assert!(official_package(&path).is_err());
            assert!(sandbox_service(&path).is_err());
        }
        assert!(fresh_destination(test.path(), None).is_err());
        let sub = test.path().join("engine");
        assert!(fresh_destination(&sub, Some(test.path())).is_err());
        assert!(fresh_destination(&sub, None).is_ok());
        assert!(!sub.exists());
    }
    #[test]
    fn link_and_write_boundaries() {
        let test = tempfile::tempdir().unwrap();
        let original = test.path().join("original.txt");
        let alias = test.path().join("alias.txt");
        fs::write(&original, "原件").unwrap();
        fs::hard_link(&original, &alias).unwrap();
        assert!(input_file(&original).is_err());
        assert!(input_file(&alias).is_err());
        let fixed = Manifest::from([("bin/x".to_owned(), hex::encode(Sha256::digest("小文件")))]);
        let mut dst = Builder::new(test.path(), &fixed);
        assert!(
            dst.install("../target", &mut "小文件".as_bytes(), 9)
                .is_err()
        );
        assert!(dst.install("bin/x", &mut "小文件".as_bytes(), 10).is_err());
        assert!(!test.path().join("bin").exists());
    }
}
