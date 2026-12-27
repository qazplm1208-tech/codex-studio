//! 载荷是附在原生引导器之后的标准 ZIP。先验清单和助手，再逐文件流式校验。
//! 中央目录不是信任来源。所有可写文件名只能来自编译时已绑定摘要的清单。
use super::*;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    io::{BufReader, Read, Seek, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
};
use zip::{CompressionMethod, ZipArchive};
const SIZE: u64 = 1024 * 1024 * 1024;
const MAX: u64 = 3 * SIZE;
const CHUNK: usize = 256 * 1024;
fn valid(v: &str) -> bool {
    v.len() == 64
        && v.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn plain_dir(d: &Path) -> bool {
    d.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && m.file_attributes() & 0x400 == 0)
}
fn regular(f: &Path) -> bool {
    f.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.file_attributes() & 0x400 == 0)
}
fn valid_rel(p: &str) -> bool {
    if p.is_empty()
        || p.len() > 512
        || p.chars()
            .any(|c| c.is_control() || "\\:*?\"<>|".contains(c))
    {
        return false;
    }
    p.split('/').all(|s| {
        if s.is_empty() || s.len() > 255 || s.ends_with(['.', ' ']) {
            return false;
        }
        let stem = s.split('.').next().unwrap_or_default().to_ascii_uppercase();
        !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
    })
}
struct Stage {
    dir: PathBuf,
    dirs: Vec<PathBuf>,
    files: Vec<PathBuf>,
}
impl Stage {
    fn make(base: &Path) -> Result<Self> {
        let local = matches!(base.components().next(),Some(std::path::Component::Prefix(p))if matches!(p.kind(),std::path::Prefix::Disk(_)|std::path::Prefix::VerbatimDisk(_)));
        need(
            local && base.is_absolute() && base.ancestors().all(plain_dir),
            "请使用本机普通临时目录，不能包含重解析点。",
        )?;
        let dir = base.join(format!(
            "CodexStudio-Setup-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir(&dir).map_err(|e| Failure::io("创建本次安装的临时目录", e))?;
        need(plain_dir(&dir), "安装临时目录发生变化。")?;
        Ok(Self {
            files: vec![dir.join("setup-result.ini")],
            dirs: vec![],
            dir,
        })
    }
    fn create(&mut self, name: &str) -> Result<File> {
        need(
            valid_rel(name) && plain_dir(&self.dir),
            "安装文件的相对位置无效。",
        )?;
        let mut dir = self.dir.clone();
        let mut iter = name.split('/').peekable();
        while let Some(part) = iter.next() {
            dir.push(part);
            if iter.peek().is_some() {
                if !dir
                    .try_exists()
                    .map_err(|e| Failure::io("检查临时目录", e))?
                {
                    fs::create_dir(&dir).map_err(|e| Failure::io("创建临时目录", e))?;
                    self.dirs.push(dir.clone());
                }
                need(plain_dir(&dir), "临时子目录发生变化，已中止解压。")?;
            }
        }
        let handle = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&dir)
            .map_err(|e| Failure::io("创建临时文件", e))?;
        self.files.push(dir);
        Ok(handle)
    }
    fn below(&self, path: &Path) -> bool {
        path.starts_with(&self.dir)
            && path != self.dir
            && plain_dir(&self.dir)
            && path
                .ancestors()
                .skip(1)
                .take_while(|p| *p != self.dir)
                .all(plain_dir)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        // 不遍历外部写入物；未知文件留在原地，绝不跟随目录链接。
        for f in &self.files {
            if self.below(f) && regular(f) {
                let _ = fs::remove_file(f);
            }
        }
        for d in self.dirs.iter().rev() {
            if self.below(d) && plain_dir(d) {
                let _ = fs::remove_dir(d);
            }
        }
        if plain_dir(&self.dir) {
            let _ = fs::remove_dir(&self.dir);
        }
    }
}
fn guard(path: &Path, expected: &str) -> Result<File> {
    need(regular(path), "安装检查程序不在暂存目录中。")?;
    let mut f = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|e| Failure::io("锁定安装助手", e))?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| Failure::io("核对安装助手", e))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    need(
        format!("{:x}", hash.finalize()) == expected,
        "写入的安装助手与发布版本不一致。",
    )?;
    f.rewind().map_err(|e| Failure::io("复位安装助手", e))?;
    Ok(f)
}
type Archive = ZipArchive<BufReader<File>>;
fn directory(a: &mut Archive) -> Result<BTreeMap<String, u64>> {
    need((3..=512).contains(&a.len()), "安装包中的文件数异常。")?;
    need(
        !a.has_duplicate_names() && matches!(a.has_overlapping_entries(), Ok(false)),
        "安装包有重复或重叠条目。",
    )?;
    let mut total = 0u64;
    let mut names = BTreeSet::new();
    let mut plan = BTreeMap::new();
    for i in 0..a.len() {
        let f = a
            .by_index_raw(i)
            .map_err(|_| Failure::from("安装包目录已损坏，请重新下载。"))?;
        let name =
            std::str::from_utf8(f.name_raw()).map_err(|_| Failure::from("安装包文件名无效。"))?;
        need(
            valid_rel(name)
                && f.name().is_ok_and(|n| name == n.as_ref())
                && f.is_file()
                && !f.is_symlink()
                && !f.encrypted()
                && f.enclosed_name().is_some(),
            "安装包中有不允许的文件或路径。",
        )?;
        need(
            matches!(f.compression(), CompressionMethod::Zstd),
            "安装包的压缩格式不受支持。",
        )?;
        need(
            matches!(name, "SetupHost.exe" | "payload.json") || name.starts_with("payload/"),
            "安装包包含未列出的入口。",
        )?;
        total = total.saturating_add(f.size());
        need(
            f.size() <= SIZE && total <= MAX && f.compressed_size() <= SIZE,
            "安装包展开量超出限制。",
        )?;
        need(names.insert(name.to_lowercase()), "安装包内有同名条目。")?;
        plan.insert(name.to_owned(), f.size());
    }
    need(
        plan.get("SetupHost.exe")
            .is_some_and(|n| (1..=32 * 1024 * 1024).contains(n))
            && plan
                .get("payload.json")
                .is_some_and(|n| (1..=8_000_000).contains(n)),
        "缺少有效安装助手或载荷清单。",
    )?;
    Ok(plan)
}
fn manifest(raw: &[u8], plan: &BTreeMap<String, u64>) -> Result<BTreeMap<String, String>> {
    let mut p: serde_json::Value =
        serde_json::from_slice(raw).map_err(|_| Failure::from("无法读取已核验的安装清单。"))?;
    need(p["version"] == VERSION, "安装包版本与程序版本不同。")?;
    let map: BTreeMap<String, String> = serde_json::from_value(p["files"].take())
        .map_err(|_| Failure::from("缺少文件摘要清单。"))?;
    need(
        map.len() + 2 == plan.len()
            && map.iter().all(|(name, h)| {
                valid_rel(name) && valid(h) && plan.contains_key(&format!("payload/{name}"))
            }),
        "安装包中的实际文件与清单不符。",
    )?;
    Ok(map)
}
fn extract(
    a: &mut Archive,
    stage: &mut Stage,
    name: &str,
    expected: &str,
    job: &Job,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let mut source = a
        .by_name(name)
        .map_err(|_| Failure::from("安装包中的文件无法读取。"))?;
    let mut out = stage.create(name)?;
    let mut count = 0u64;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        job.live()?;
        let n = source
            .read(&mut buf)
            .map_err(|_| Failure::from("载荷分块已损坏，请重新下载安装包。"))?;
        if n == 0 {
            break;
        }
        count = count.saturating_add(n as u64);
        need(
            count <= source.size() && count <= SIZE,
            "文件展开大小与安装清单不同。",
        )?;
        out.write_all(&buf[..n])
            .map_err(|e| Failure::io("解压固定引擎", e))?;
        hash.update(&buf[..n]);
        progress(n as u64);
    }
    need(
        count == source.size() && format!("{:x}", hash.finalize()) == expected,
        "安装组件摘要不匹配，尚未切换程序，请重新下载。",
    )?;
    Ok(())
}
pub(super) fn run(file: &Path, o: &Options, job: &Job) -> Result<String> {
    need(
        option_env!("STUDIO_BUILD_VERSION") == Some(VERSION) && valid(INDEX) && valid(HOST),
        "此引导器尚未绑定发行清单和安装助手。",
    )?;
    unpack(file, o, job, &env::temp_dir(), INDEX, HOST)
}
fn unpack(
    file: &Path,
    o: &Options,
    job: &Job,
    base: &Path,
    index: &str,
    host: &str,
) -> Result<String> {
    job.progress("正在核对载荷清单和安装组件…", Some(0));
    job.live()?;
    let input = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(file)
        .map_err(|e| Failure::io("打开安装包", e))?;
    need(
        input
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() < SIZE),
        "安装程序体积异常，无法继续。",
    )?;
    let mut zip = ZipArchive::new(BufReader::with_capacity(CHUNK, input))
        .map_err(|_| Failure::from("安装包不完整，请从正式发布页重新下载。"))?;
    let plan = directory(&mut zip)?;
    let mut stage = Stage::make(base)?;
    extract(&mut zip, &mut stage, "payload.json", index, job, |_| {})?;
    let data =
        fs::read(stage.dir.join("payload.json")).map_err(|e| Failure::io("读取安装清单", e))?;
    need(
        format!("{:x}", Sha256::digest(&data)) == index,
        "落盘后的安装清单发生变化。",
    )?;
    let map = manifest(&data, &plan)?;
    extract(&mut zip, &mut stage, "SetupHost.exe", host, job, |_| {})?;
    let mut helper = guard(&stage.dir.join("SetupHost.exe"), host)?;
    if !o.verify {
        job.progress("正在检查安装位置、可用空间和旧版状态…", Some(1));
        job.live()?;
        invoke(&stage.dir, "check", o, job)?;
    }
    {
        let mut uninstall = stage.create("Uninstall.exe")?;
        io::copy(&mut helper, &mut uninstall).map_err(|e| Failure::io("暂存卸载程序", e))?;
    }
    let _uninstall = guard(&stage.dir.join("Uninstall.exe"), host)?;
    let mut done = 0;
    let mut shown = 0;
    let total = map
        .keys()
        .map(|s| plan[&format!("payload/{s}")])
        .sum::<u64>()
        .max(1);
    for (name, want) in &map {
        extract(
            &mut zip,
            &mut stage,
            &format!("payload/{name}"),
            want,
            job,
            |n| {
                done += n;
                let p = (done * 100 / total) as u32;
                if p > shown {
                    job.progress(&format!("正在解压并核对固定引擎和本地组件…  {p}%"), Some(p));
                    shown = p;
                }
            },
        )?;
    }
    job.live()?;
    if o.verify {
        return Ok(format!("已独立解压并核验 {} 项文件。", map.len()));
    }
    // 解压期间旧版程序可能被重新打开；进入不可取消的提交阶段前再确认一次。
    if !o.quiet && o.target.join(".codex-studio-install.json").is_file() {
        invoke(&stage.dir, "ready", o, job)?;
    }
    job.begin()?;
    job.progress(
        "正在装配已核验的组件，获取并验证官方界面。此阶段请勿关闭向导。",
        None,
    );
    invoke(&stage.dir, "install", o, job)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use zip::{ZipWriter, write::SimpleFileOptions};
    fn hash(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }
    fn case(
        unknown: bool,
        bad: bool,
        cancel: bool,
        change_host: bool,
        change_data: bool,
    ) -> Result<String> {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("原生验收 测试");
        fs::create_dir(&base).unwrap();
        let file = base.join("试装包.exe");
        let data = &vec![2u8; CHUNK * 2 + 176];
        let mock = b"Test-only-host";
        let index=serde_json::json!({"version":VERSION,"files":{"desktop/Codex Studio.exe":hash(data)},"pins":{}}).to_string();
        let mut archive = ZipWriter::new(Cursor::new(Vec::<u8>::new()));
        let attrs = SimpleFileOptions::default().compression_method(CompressionMethod::Zstd);
        for (name, bytes) in [
            ("SetupHost.exe", mock.as_slice()),
            ("payload.json", index.as_bytes()),
            (
                "payload/desktop/Codex Studio.exe",
                if change_data {
                    b"bad".as_slice()
                } else {
                    data.as_slice()
                },
            ),
        ] {
            archive.start_file(name, attrs).unwrap();
            archive.write_all(bytes).unwrap();
        }
        if unknown {
            archive.start_file("payload/other.exe", attrs).unwrap();
            archive.write_all(&[1]).unwrap();
        }
        let mut prefix = vec![42; 2 * 1024 * 1024];
        prefix.extend(archive.finish().unwrap().into_inner());
        fs::write(&file, prefix).unwrap();
        let op = Options {
            target: base.join("Codex Studio"),
            verify: true,
            portable: true,
            desktop: false,
            quiet: true,
        };
        let job = Job {
            tx: None,
            state: Arc::new(AtomicU8::new(if cancel { CANCEL } else { 0 })),
        };
        let a = unpack(
            &file,
            &op,
            &job,
            &base,
            &hash(if bad {
                b"bad".as_slice()
            } else {
                index.as_bytes()
            }),
            &hash(if change_host { b"bad".as_slice() } else { mock }),
        );
        assert!(!op.target.exists());
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
        a
    }
    #[test]
    fn prefixed_zip() {
        let good = case(false, false, false, false, false);
        assert!(good.is_ok(), "{good:?}");
        for i in 0..5 {
            let failure = case(i == 0, i == 1, i == 2, i == 3, i == 4).unwrap_err();
            assert_eq!(failure.code, if i == 2 { 1602 } else { 14 });
        }
    }
    #[test]
    fn relative_paths() {
        for bad in [
            "", "a//b", "f/..", "./a", "a/./c", "/a/b", "X:a", "a:b", "x\\z", "nul", "prn.txt",
            "aux.bin", "com2.exe", "f.", "a./b", "file ", "a/b\t", "../file",
        ] {
            assert!(!valid_rel(bad), "{bad}")
        }
        for ok in [
            ".agents/plugins/marketplace.json",
            "foo/正常 文件",
            "desktop/Codex Studio.exe",
        ] {
            assert!(valid_rel(ok))
        }
    }
    #[test]
    fn never_remove_unknown_files() {
        let tmp = tempfile::tempdir().unwrap();
        let mut stage = Stage::make(tmp.path()).unwrap();
        drop(stage.create("a/b").unwrap());
        let p = stage.dir.join("a/unknown");
        fs::write(&p, b"test").unwrap();
        drop(stage);
        assert_eq!(fs::read(p).unwrap(), b"test")
    }
}
