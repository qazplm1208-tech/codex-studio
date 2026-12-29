//! 桌面原包的来源、缓存与激活条件。安装器和手动、自动更新共用同一验证路径。
//! 本地文件名、长度或历史索引均不能独立授权复用官方包。
use crate::{
    fault::{Fault, IoResult, Result, check},
    files::{self, decode, encode, guard, inspect_file, local_dir, special, version},
    package::{self, CHANNEL, LIMIT, Receipt},
    platform::NamedLock,
    transport::{self, Remote},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

const KNOWN_SIZE: u64 = 855219759;
const KNOWN_TAG: &str = "\"0x8DF653DF71B933A\"";
const KNOWN_SHA: &str = "616b57398349bc3585363302bf6033517cb80a796fa4b2ee545b9415c12f2fd4";
const LOCK: &str = r"Local\CodexStudio-Official-X64-01774";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Install,
    Manual,
    Ready,
    Prefetch,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    ok: bool,
    pub package: Option<Receipt>,
    pub changed: bool,
    pub status: &'static str,
    pub cache_deferred: bool,
}

fn result(
    package: Option<Receipt>,
    changed: bool,
    deferred: bool,
    status: &'static str,
) -> Response {
    let status = if deferred {
        "官方组件已完整验证，原包缓存暂时无法更新。下次可能重新下载。"
    } else {
        status
    };
    Response {
        ok: true,
        package,
        changed,
        status,
        cache_deferred: deferred,
    }
}

pub fn destination(path: &Path) -> Result<PathBuf> {
    let root = local_dir(path)?;
    let short = special(&root, ".cs-ui-", 12) && special(files::parent(&root)?, ".cs-new-", 12);
    check(
        short || special(&root, ".studio-stage-", 16) || special(&root, ".studio-source-", 16),
        10,
        "只接受独立的程序候选目录。",
    )?;
    guard(&root)?;
    check(
        files::directory_empty(&root)?,
        10,
        "只允许将官方原包提取到空候选目录。",
    )?;
    Ok(root)
}

struct Cache {
    dir: PathBuf,
    local: PathBuf,
    index: PathBuf,
}

fn known(head: &Remote) -> bool {
    head.size == KNOWN_SIZE && head.tag == KNOWN_TAG
}

fn stamp(path: &Path) -> Result<String> {
    // .NET 的 UTC Ticks 以公元 1 年起算，Windows FILETIME 以 1601 年起算，兼容 c7 索引。
    let ticks = fs::metadata(path)
        .stage(10, "读取官方包修改时间")?
        .last_write_time();
    Ok((ticks.saturating_add(504911232000000000)).to_string())
}

fn optional_cache(result: Result<()>, candidate_ready: bool) -> Result<bool> {
    match result {
        Ok(()) => Ok(false),
        Err(e) if candidate_ready && e.code == 19 && e.status.is_some() => Ok(true),
        Err(e) => Err(e),
    }
}

fn compare(record: &Receipt, floor: Option<[u32; 4]>, mode: Mode) -> Result<bool> {
    let ver = version(&record.version).ok_or_else(|| Fault::new(10, "官方原包版本无效。"))?;
    Ok(mode == Mode::Install || (mode != Mode::Prefetch && floor.is_some_and(|cur| ver > cur)))
}

impl Cache {
    fn open(dir: PathBuf) -> Result<Self> {
        files::ensure_dir(&dir)?;
        Ok(Self {
            local: dir.join("ChatGPT-x64.msix"),
            index: dir.join("latest.json"),
            dir,
        })
    }

    fn read(&self) -> Result<Option<Receipt>> {
        let Some(len) = inspect_file(&self.local)? else {
            return Ok(None);
        };
        let Some(size) = inspect_file(&self.index)? else {
            return Ok(None);
        };
        if size > 32768 || len == 0 || len >= LIMIT {
            return Ok(None);
        }
        let bytes = files::small_file(&self.index, 32768)?;
        let Ok(rec) = decode::<Receipt>(&bytes, 10, "官方源索引不可读。") else {
            return Ok(None);
        };
        if rec.source != CHANNEL
            || version(&rec.version).is_none()
            || rec.bytes != len
            || !files::hex(&rec.sha256, 64)
            || !rec.etag.as_deref().is_some_and(transport::valid_etag)
        {
            return Ok(None);
        }
        Ok(Some(rec))
    }

    fn remember(&self, rec: &mut Receipt) -> Result<()> {
        rec.modified = Some(stamp(&self.local)?);
        files::atomic_write(&self.index, &encode(rec)?)
    }

    fn note(&self, good: bool, text: &str, receipt: Option<&Receipt>) -> Result<()> {
        let status = self.dir.join("last-check.json");
        let current = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let previous = files::small_file(&status, 4096)
            .ok()
            .and_then(|v| serde_json::from_slice::<Value>(&v).ok());
        let last = if good {
            Some(current.as_str())
        } else {
            previous
                .as_ref()
                .and_then(|v| v["success"].as_str())
                .filter(|s| s.len() <= 48)
        };
        let new = json!({"checkedAt":current,"success":last,"state":if good{"ok"}else{"failed"},
            "version":receipt.map(|rec|rec.version.as_str()),"note":text});
        files::atomic_write(&status, &encode(&new)?)
    }

    fn offline(
        &self,
        prior: Option<Receipt>,
        out: Option<&Path>,
        floor: Option<[u32; 4]>,
    ) -> Result<Response> {
        let Some(rec) = prior else {
            return Ok(result(None, false, false, "暂无已就绪的新界面。"));
        };
        if !compare(&rec, floor, Mode::Ready)? {
            return Ok(result(Some(rec), false, false, "暂无已就绪的新界面。"));
        }
        let mut held = files::unlock_read(&self.local).stage(10, "核对已缓存的官方包")?;
        check(
            files::digest_file(&mut held).stage(10, "核对已缓存的官方包摘要")? == rec.sha256,
            10,
            "已缓存包需要重新下载。",
        )?;
        let checked = package::inspect(
            &self.local,
            &mut held,
            out,
            rec.etag.as_deref(),
            floor,
            false,
        )?;
        check(
            checked.sha256 == rec.sha256 && checked.version == rec.version,
            10,
            "官方原包和缓存记录不一致。",
        )?;
        Ok(result(
            Some(checked),
            true,
            false,
            "已读取通过验证的官方新版。",
        ))
    }

    fn current(
        &self,
        prior: Option<&Receipt>,
        mode: Mode,
        out: Option<&Path>,
        floor: Option<[u32; 4]>,
        head: &Remote,
    ) -> Result<Option<Response>> {
        let same = prior.filter(|v| {
            v.etag.as_ref() == Some(&head.tag)
                && v.bytes == head.size
                && (!known(head) || v.sha256 == KNOWN_SHA)
        });
        let initial = mode == Mode::Install;
        let background = mode == Mode::Prefetch;
        let Some(length) = inspect_file(&self.local)? else {
            return Ok(None);
        };
        if length != head.size {
            return Ok(None);
        }
        if background
            && let Some(old) = same
            && old.modified.as_deref() == Some(stamp(&self.local)?.as_str())
        {
            // 此分支不提取、不启用、不执行文件。即使后台跳过扫描，激活前仍要完整验签。
            return Ok(Some(result(
                Some(old.clone()),
                false,
                false,
                "官方文件标记、长度和修改时间未变。",
            )));
        }
        let expected = if known(head) {
            KNOWN_SHA
        } else if let Some(old) = same {
            &old.sha256
        } else {
            return Ok(None);
        };
        let mut held = match files::unlock_read(&self.local) {
            Err(e)
                if !background && matches!(e.raw_os_error(), Some(2 | 3 | 5 | 32 | 33 | 1224)) =>
            {
                return Ok(None);
            }
            v => v.stage(10, "读取官方原包缓存")?,
        };
        if files::digest_file(&mut held).stage(10, "校验现有包摘要")? != expected {
            return Ok(None);
        }
        if background && let Some(old) = same {
            let mut old = old.clone();
            self.remember(&mut old)?;
            return Ok(Some(result(
                Some(old),
                false,
                false,
                "官方缓存摘要已重新核验。",
            )));
        }
        let mut checked =
            package::inspect(&self.local, &mut held, out, Some(&head.tag), floor, initial)?;
        check(
            checked.sha256 == expected,
            10,
            "核验中原包摘要改变，拒绝启用。",
        )?;
        if let Some(old) = prior {
            check(
                version(&checked.version) >= version(&old.version),
                10,
                "检测到旧于缓存的官方原包，已保留现有版本。",
            )?;
        }
        let changed = compare(&checked, floor, mode)?;
        let fresh_stamp = stamp(&self.local)?;
        let update = same.is_none_or(|x| {
            x.modified.as_ref() != Some(&fresh_stamp) || x.version != checked.version
        });
        let deferred =
            update && optional_cache(self.remember(&mut checked), out.is_some() && changed)?;
        Ok(Some(result(
            Some(checked),
            changed,
            deferred,
            "已在线确认并复用通过验签的官方包。",
        )))
    }

    fn online(
        &self,
        prior: Option<&Receipt>,
        mode: Mode,
        out: Option<&Path>,
        floor: Option<[u32; 4]>,
        head: &Remote,
        download: impl FnOnce(&Remote, &Path) -> Result<()>,
    ) -> Result<Response> {
        if let Some(ok) = self.current(prior, mode, out, floor, head)? {
            return Ok(ok);
        }
        let file = self.dir.join(format!("download-{}.msix", files::uuid(32)));
        let outcome = (|| {
            download(head, &file)?;
            inspect_file(&file)?;
            let mut held = files::unlock_read(&file).stage(10, "读取下载的原包")?;
            let mut checked = package::inspect(
                &file,
                &mut held,
                out,
                Some(&head.tag),
                floor,
                mode == Mode::Install,
            )?;
            check(
                checked.bytes == head.size,
                10,
                "下载的原包长度与线上标记不符。",
            )?;
            if known(head) {
                check(
                    checked.sha256 == KNOWN_SHA,
                    10,
                    "已知原包的完整摘要不匹配。",
                )?;
            }
            if let Some(old) = prior {
                check(
                    version(&checked.version) >= version(&old.version),
                    10,
                    "官方原包版本回退，已保留现有版本。",
                )?;
            }
            let changed = compare(&checked, floor, mode)?;
            checked.modified = Some(stamp(&file)?);
            drop(held);
            // 只有已经实际提取且通过所有签名和内容校验的候选才容许推迟非必要缓存写入。
            let saved = files::replace_file(&file, &self.local)
                .and_then(|_| files::atomic_write(&self.index, &encode(&checked)?));
            let deferred = optional_cache(saved, out.is_some() && changed)?;
            Ok(result(
                Some(checked),
                changed,
                deferred,
                "已下载并核验 OpenAI 官方 x64 原包。",
            ))
        })();
        if guard(&self.dir).is_ok()
            && file.parent() == Some(&self.dir)
            && inspect_file(&file).is_ok_and(|s| s.is_some())
        {
            let _ = fs::remove_file(file);
        }
        outcome
    }
}

pub fn invoke(
    mode: Mode,
    destination_path: Option<&Path>,
    floor: Option<&str>,
) -> Result<Response> {
    let destination = destination_path.map(destination).transpose()?;
    let minimum = floor
        .map(|s| version(s).ok_or_else(|| Fault::new(10, "已安装版本号无效。")))
        .transpose()?;
    let initial = mode == Mode::Install;
    let offline = mode == Mode::Ready;
    let prefetch = mode == Mode::Prefetch;
    check(
        prefetch == destination.is_none() && (prefetch || initial || minimum.is_some()),
        10,
        "官方源操作缺少有效目录或当前版本。",
    )?;
    let dir = files::local_root()?.join(r"CodexPinned-0.177.4\official-source");
    let cache = Cache::open(dir)?;
    let Some(_lock) = NamedLock::acquire(LOCK, if offline || prefetch { 0 } else { 120000 })?
    else {
        if offline || prefetch {
            return Ok(result(
                None,
                false,
                false,
                "正在下载官方界面，暂用当前版本。",
            ));
        }
        return Err(Fault::new(10, "另一个进程正在获取官方原包，请稍后重试。"));
    };
    let prior = match cache.read() {
        Err(e) if mode != Mode::Ready && e.transient => None,
        other => other?,
    };
    if offline {
        return cache.offline(prior, destination.as_deref(), minimum);
    }
    let outcome = transport::head().and_then(|remote| {
        cache.online(
            prior.as_ref(),
            mode,
            destination.as_deref(),
            minimum,
            &remote,
            transport::download,
        )
    });
    match &outcome {
        Ok(reply) => {
            let _ = cache.note(true, reply.status, reply.package.as_ref());
        }
        Err(e) => {
            let _ = cache.note(false, &e.to_string(), None);
        }
    }
    outcome
}

pub fn inspect(path: &Path) -> Result<Response> {
    let local = local_dir(path)?;
    guard(files::parent(&local)?)?;
    let mut stream: File = files::unlock_read(&local).stage(10, "打开官方包")?;
    let signed = package::inspect(&local, &mut stream, None, None, None, false)?;
    Ok(result(
        Some(signed),
        false,
        false,
        "官方包签名、发布者、架构与块表检查通过。",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_for_integrity_errors() {
        let denied = || Fault::io(19, "发布缓存副本", std::io::Error::from_raw_os_error(32));
        assert!(optional_cache(Err(denied()), true).unwrap());
        assert!(optional_cache(Err(denied()), false).is_err());
        assert!(optional_cache(Err(Fault::official("核验签名", "校验失败")), true).is_err());
    }

    #[test]
    fn file_in_use() {
        let root = std::env::temp_dir().join(format!("sharing-{}", files::uuid(16)));
        fs::create_dir(&root).unwrap();
        let old = root.join("local.txt");
        let fresh = root.join("new.txt");
        fs::write(&old, b"old").unwrap();
        fs::write(&fresh, b"new").unwrap();
        let lock = files::unlock_read(&old).unwrap();
        let err = files::replace_file(&fresh, &old).unwrap_err();
        assert_eq!(err.status, Some(0x80070020));
        assert!(optional_cache(Err(err), true).unwrap());
        assert_eq!(fs::read(&old).unwrap(), b"old");
        drop(lock);
        files::replace_file(&fresh, &old).unwrap();
        assert_eq!(fs::read(&old).unwrap(), b"new");
        fs::remove_file(old).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn candidate_boundary() {
        let root = std::env::temp_dir().join(format!("candidate-{}", files::uuid(16)));
        fs::create_dir(&root).unwrap();
        assert!(destination(&root).is_err());
        let path = root.join(format!(".studio-stage-{}", files::uuid(16)));
        fs::create_dir(&path).unwrap();
        assert!(destination(&path).is_ok());
        fs::write(path.join("item"), b"x").unwrap();
        assert!(destination(&path).is_err());
        files::discard(&path, &root, ".studio-stage-", 16).unwrap();
        fs::remove_dir(root).unwrap();
    }
}

#[cfg(test)]
mod cache_regressions {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    const KNOWN_VERSION: &str = "26.1218.14179.0";
    const PREVIOUS_SIZE: u64 = 855231348;
    const PREVIOUS_TAG: &str = "\"0x8DF614B1C6697CB\"";

    #[test]
    fn known_requires_exact_size_and_tag() {
        let mut head = Remote {
            size: KNOWN_SIZE,
            tag: KNOWN_TAG.into(),
            ranges: true,
        };
        assert!(known(&head));
        head.size = PREVIOUS_SIZE;
        assert!(!known(&head));
        head.tag = PREVIOUS_TAG.into();
        assert!(!known(&head));
        head.size = KNOWN_SIZE;
        assert!(!known(&head));
        head.tag = KNOWN_TAG.to_ascii_lowercase();
        assert!(!known(&head));
    }

    struct Fixture {
        parent: PathBuf,
        root: PathBuf,
        out: PathBuf,
        cache: Cache,
    }
    impl Fixture {
        fn new() -> Self {
            let parent = files::local_dir(&std::env::temp_dir()).unwrap();
            let root = parent.join(format!("source-test-{}", files::uuid(16)));
            fs::create_dir(&root).unwrap();
            let cache = Cache::open(root.join("含 空格 的本机缓存")).unwrap();
            let ui = files::uuid(12);
            let out = root
                .join(format!(".cs-new-{ui}"))
                .join(format!(".cs-ui-{}", files::uuid(12)));
            files::ensure_dir(&out).unwrap();
            assert_eq!(destination(&out).unwrap(), out);
            Self {
                parent,
                root,
                out,
                cache,
            }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = files::discard(&self.root, &self.parent, "source-test-", 16);
        }
    }

    #[test]
    fn malformed_cache_and_failure() {
        let demo = Fixture::new();
        let cache = &demo.cache;
        fs::write(&cache.index, b"{").unwrap();
        fs::write(&cache.local, b"sample").unwrap();
        assert!(cache.read().unwrap().is_none());
        let head = Remote {
            size: 7,
            tag: "\"other\"".into(),
            ranges: false,
        };
        let broken = cache.online(None, Mode::Install, Some(&demo.out), None, &head, |_, p| {
            fs::write(p, b"no-msix").unwrap();
            Ok(())
        });
        let error = broken.err().unwrap();
        assert_eq!(error.code, 10);
        assert_eq!(error.phase, "核验 MSIX 签名");
        assert_eq!(fs::read(&cache.local).unwrap(), b"sample");
        assert!(files::directory_empty(&demo.out).unwrap());
        let truncated = cache.online(None, Mode::Install, Some(&demo.out), None, &head, |_, _| {
            Err(Fault::io(
                10,
                "读取官方原包",
                std::io::Error::from(std::io::ErrorKind::UnexpectedEof),
            ))
        });
        let storage = truncated.err().unwrap();
        assert_eq!(storage.status, Some(0x80070026));
        assert!(storage.to_string().contains("读取官方原包"));
        let full = Fault::io(10, "提取官方组件", std::io::Error::from_raw_os_error(112));
        assert!(full.to_string().contains("0x80070070"));
        assert!(!full.transient);
        assert!(optional_cache(Err(full), true).is_err());
    }

    #[test]
    fn unsigned_cache_is_not_trusted_even_when_index_matches() {
        let demo = Fixture::new();
        let cache = &demo.cache;
        fs::write(&cache.local, b"not-msix").unwrap();
        let head = Remote {
            size: 8,
            tag: "\"external\"".into(),
            ranges: false,
        };
        let mut index = Receipt {
            source: CHANNEL.into(),
            version: KNOWN_VERSION.into(),
            bytes: head.size,
            etag: Some(head.tag.clone()),
            sha256: files::digest(&cache.local).unwrap(),
            modified: None,
        };
        cache.remember(&mut index).unwrap();
        let prior = cache.read().unwrap().unwrap();
        let error = cache
            .current(Some(&prior), Mode::Install, Some(&demo.out), None, &head)
            .err()
            .unwrap();
        assert_eq!(error.phase, "核验 MSIX 签名");
        assert!(files::directory_empty(&demo.out).unwrap());
    }

    #[test]
    #[ignore = "需显式提供新原包；无缓存索引时仍要核对预置摘要和签名"]
    fn signed_current_cache_without_index() {
        let mut demo = Fixture::new();
        let cache = &mut demo.cache;
        cache.local =
            PathBuf::from(std::env::var_os("STUDIO_QA_PACKAGE").expect("缺少已核验的官方样本"));
        let head = Remote {
            size: KNOWN_SIZE,
            tag: KNOWN_TAG.into(),
            ranges: true,
        };
        assert!(cache.read().unwrap().is_none());
        let checked = cache
            .current(None, Mode::Install, None, None, &head)
            .unwrap()
            .unwrap()
            .package
            .unwrap();
        assert_eq!(checked.version, KNOWN_VERSION);
        assert_eq!(checked.sha256, KNOWN_SHA);
        assert_eq!(cache.read().unwrap().unwrap().etag, Some(head.tag));
    }

    #[test]
    #[ignore = "需显式提供上一版已签名原包；只读原件，索引只写入临时目录"]
    fn signed_previous_cache_requires_reverification() {
        let mut demo = Fixture::new();
        let cache = &mut demo.cache;
        cache.local = PathBuf::from(
            std::env::var_os("STUDIO_QA_PREVIOUS_PACKAGE").expect("缺少已核验的上一版原包"),
        );
        let old = Remote {
            size: PREVIOUS_SIZE,
            tag: PREVIOUS_TAG.into(),
            ranges: true,
        };
        let mut index = Receipt {
            source: CHANNEL.into(),
            version: "26.1218.6710.0".into(),
            bytes: old.size,
            etag: Some(old.tag.clone()),
            sha256: "d98ac5f5b85e76103f81706838c31a6efb944c6ae358f1cfad10b2970bbdf912".into(),
            modified: None,
        };
        cache.remember(&mut index).unwrap();
        let prior = cache.read().unwrap().unwrap();
        let lookup = |head: &Remote| {
            cache
                .current(Some(&prior), Mode::Install, None, None, head)
                .unwrap()
        };
        let fresh = Remote {
            size: KNOWN_SIZE,
            tag: KNOWN_TAG.into(),
            ranges: true,
        };
        assert!(lookup(&fresh).is_none());
        let checked = lookup(&old).unwrap().package.unwrap();
        assert_eq!(checked.version, index.version);
        assert_eq!(checked.sha256, index.sha256);
        assert_eq!(checked.etag, index.etag);
    }

    #[test]
    #[ignore = "显式指定已核验原包，只在临时目录复现 c7 原来的共享冲突"]
    fn signed_file_in_use() {
        let original =
            PathBuf::from(std::env::var_os("STUDIO_QA_PACKAGE").expect("缺少已核验的官方样本"));
        assert_eq!(files::digest(&original).unwrap(), KNOWN_SHA);
        for case in [
            "只读占用",
            "索引不完整",
            "索引占用",
            "旧缓存占用",
            "缓存独占",
        ] {
            let demo = Fixture::new();
            let cache = &demo.cache;
            fs::copy(&original, &cache.local).unwrap();
            assert_eq!(files::digest(&cache.local).unwrap(), KNOWN_SHA);
            if case == "索引不完整" {
                fs::write(&cache.index, b"{").unwrap();
            }
            if case == "索引占用" {
                let old = Receipt {
                    source: CHANNEL.into(),
                    version: KNOWN_VERSION.into(),
                    bytes: KNOWN_SIZE,
                    etag: Some(KNOWN_TAG.into()),
                    sha256: KNOWN_SHA.into(),
                    modified: None,
                };
                fs::write(&cache.index, files::encode(&old).unwrap()).unwrap();
            }
            let lock_file = if case == "索引占用" {
                &cache.index
            } else {
                &cache.local
            };
            let share = if case == "缓存独占" { 0 } else { 1 };
            let lock = File::options()
                .read(true)
                .share_mode(share)
                .open(lock_file)
                .unwrap();
            let prior = cache.read().unwrap();
            let head = Remote {
                size: KNOWN_SIZE,
                tag: if case == "旧缓存占用" {
                    "\"changed\"".into()
                } else {
                    KNOWN_TAG.into()
                },
                ranges: true,
            };
            let mut transfers = 0;
            let returned = cache
                .online(
                    prior.as_ref(),
                    Mode::Install,
                    Some(&demo.out),
                    None,
                    &head,
                    |_, p| {
                        transfers += 1;
                        fs::copy(&original, p).unwrap();
                        Ok(())
                    },
                )
                .unwrap();
            drop(lock);
            let agreed = returned.package.unwrap();
            assert_eq!(agreed.sha256, KNOWN_SHA);
            assert_eq!(agreed.version, KNOWN_VERSION);
            let another = matches!(case, "旧缓存占用" | "缓存独占");
            assert_eq!(transfers, if another { 1 } else { 0 });
            assert_eq!(returned.cache_deferred, another || case == "索引占用");
            assert_eq!(files::digest(&cache.local).unwrap(), KNOWN_SHA);
            assert!(demo.out.join("ChatGPT.exe").is_file());
            assert!(demo.out.join(r"resources\skydive\Skydive.exe").is_file());
            assert!(!demo.out.join(r"resources\codex.exe").exists());
            println!(
                "通过 {case}，原包占用期间的完整传输 {transfers} 次，延后保存缓存 {}。",
                returned.cache_deferred
            );
        }
        assert_eq!(files::digest(&original).unwrap(), KNOWN_SHA);
    }
}
