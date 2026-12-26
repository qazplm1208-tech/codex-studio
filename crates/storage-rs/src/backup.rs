//! 兼容 c7 的加密增量备份。只通过白名单选择来源，解密导出到独立目录，不覆盖在线文件。
use crate::safe::{self, Result};
use regex::Regex;
use rusqlite::backup::{Backup, StepResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use studio_archive::crypto::VaultKey;
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
use zeroize::Zeroizing;

const CHUNK: usize = 1024 * 1024;
const KEY: &str = "无法打开当前 Windows 用户的备份密钥，请核对登录账户和备份目录。";
const FAIL: &str = "备份数据校验失败，未覆盖任何原始文件。";
const DB: &str = "数据库备份的一致性校验失败，已保留原有数据。";
const IO: &str = "备份读写失败，请核对磁盘空间和目录权限。";
const ID: &str = "请选择有效的备份编号。";
static FILE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
 r"^(?:home/(?:config\.toml|AGENTS\.md|session_index\.jsonl|\.codex-global-state\.json)|sqlite/(?:state|thread_history|turn_metadata|goals|queue|memories(?:_v2)?)_[0-9]+\.sqlite|sqlite/\.codex-global-state\.sqlite|home/sqlite/(?:codex|codex-dev)\.db|studio/(?:live-compact\.json|archive\.key|history\.sqlite))$"
).expect("备份白名单格式固定")
});
static ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{13}-[a-f0-9]{12}$").expect("备份编号格式固定"));
static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^0\.177\.4-c[1-9][0-9]{0,4}$").expect("固定版本格式"));
fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|x| x.is_ascii_digit() || matches!(x, b'a'..=b'f'))
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Counters {
    new_bytes: u64,
    reused: u64,
    blocks: u64,
    unchanged: u64,
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct StoredFile {
    name: String,
    size: u64,
    sha: String,
    parts: Vec<String>,
    stamp: Option<String>,
}
#[derive(Serialize, Deserialize, PartialEq)]
struct Manifest {
    schema: u32,
    id: String,
    version: String,
    created: u64,
    files: Vec<StoredFile>,
    counters: Counters,
}

impl Manifest {
    fn summary(&self) -> Value {
        json!({"id":self.id, "created":self.created,"version":self.version,"count":self.files.len(),
            "newBytes":self.counters.new_bytes,"reused":self.counters.reused,
            "blocks":self.counters.blocks,"unchanged":self.counters.unchanged})
    }
    fn validate(&self, id: &str) -> Result<()> {
        if self.schema != 1
            || self.id != id
            || !ID_RE.is_match(id)
            || !VERSION.is_match(&self.version)
            || self.files.is_empty()
            || self.files.len() >= 500
            || self.created > 9_007_199_254_740_991
        {
            return Err(FAIL);
        }
        let mut names = HashSet::new();
        for f in &self.files {
            if !FILE_RE.is_match(&f.name)
                || !names.insert(f.name.to_ascii_lowercase())
                || !digest(&f.sha)
                || f.parts.len() as u64 != f.size.div_ceil(CHUNK as u64)
                || !f.parts.iter().all(|n| digest(n))
                || f.stamp.as_ref().is_some_and(|s| s.len() > 2048)
            {
                return Err(FAIL);
            }
        }
        Ok(())
    }
}

pub(crate) fn location(root: &Path, local: &Path) -> PathBuf {
    let normalized = |p: &Path| {
        p.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', r"\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    if normalized(root) == normalized(&local.join("Programs").join("Codex Studio")) {
        local.join("CodexStudioBackups").join("managed-01774")
    } else {
        root.parent().unwrap_or(root).join(".studio-user-backups")
    }
}

pub(crate) fn upgrade(root: &Path, dir: &Path, version: &str) -> Result<()> {
    if root.file_name() != Some(std::ffi::OsStr::new("Codex Studio")) || !VERSION.is_match(version)
    {
        return Err("原版本或备份目录不正确。");
    }
    let cfg = safe::config(root)?;
    if cfg["autoBackup"] == false {
        return Ok(());
    }
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or(IO)?;
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|d| PathBuf::from(d).join(".codex")))
        .ok_or(IO)?;
    let sqlite = std::env::var_os("CODEX_SQLITE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.clone());
    let context = local.join("CodexPinned-0.177.4").join("live-compact");
    let keep = cfg["backupRetention"]
        .as_u64()
        .filter(|n| *n > 0)
        .unwrap_or(3)
        .min(12) as usize;
    save(root, &home, &sqlite, &context, dir, version, keep).map(|_| ())
}

struct Source {
    name: String,
    path: PathBuf,
    db: bool,
}
fn sources(root: &Path, home: &Path, sqlite: &Path, context: &Path) -> Result<Vec<Source>> {
    for p in [root, home, sqlite, context, &home.join("sqlite")] {
        safe::guard(p)?;
    }
    let mut list = Vec::new();
    let mut add = |name: String, p: PathBuf, db: bool| -> Result<()> {
        if !FILE_RE.is_match(&name) {
            return Err("不支持此类备份源。");
        }
        if safe::regular(&p)?.is_some() {
            list.push(Source { name, path: p, db });
        }
        Ok(())
    };
    add(
        "studio/live-compact.json".into(),
        root.join("live-compact.json"),
        false,
    )?;
    for name in [
        "config.toml",
        "AGENTS.md",
        "session_index.jsonl",
        ".codex-global-state.json",
    ] {
        add(format!("home/{name}"), home.join(name), false)?;
    }
    if sqlite.try_exists().map_err(|_| IO)? {
        let mut files = Vec::new();
        for entry in fs::read_dir(sqlite).map_err(|_| IO)? {
            let row = entry.map_err(|_| IO)?;
            let name = format!("sqlite/{}", row.file_name().to_string_lossy());
            if FILE_RE.is_match(&name) {
                files.push((name, row.path()));
            }
        }
        files.sort();
        for (name, p) in files {
            add(name, p, true)?;
        }
    }
    for name in ["codex.db", "codex-dev.db"] {
        add(
            format!("home/sqlite/{name}"),
            home.join("sqlite").join(name),
            true,
        )?;
    }
    add(
        "studio/archive.key".into(),
        context.join("archive.key"),
        false,
    )?;
    add(
        "studio/history.sqlite".into(),
        context.join("history.sqlite"),
        true,
    )?;
    if list.is_empty() || list.len() >= 500 {
        return Err("备份文件数量不在允许范围内。");
    }
    Ok(list)
}

fn manifest(dir: &Path, id: &str, key: &VaultKey) -> Result<Manifest> {
    if !ID_RE.is_match(id) {
        return Err(ID);
    }
    let bytes = safe::read_limit(&dir.join(format!("{id}.snapshot")), 16 * CHUNK)?;
    let plain = Zeroizing::new(
        key.unseal_backup(&bytes, &format!("snapshot/{id}"), 32 * CHUNK)
            .map_err(|_| FAIL)?,
    );
    let record: Manifest = serde_json::from_slice(&plain).map_err(|_| FAIL)?;
    record.validate(id)?;
    Ok(record)
}

fn ids(dir: &Path) -> Result<Vec<String>> {
    let mut results = Vec::new();
    for entry in fs::read_dir(dir).map_err(|_| IO)? {
        let item = entry.map_err(|_| IO)?;
        let file = item.file_name();
        if let Some(id) = file
            .to_str()
            .and_then(|s| s.strip_suffix(".snapshot"))
            .filter(|s| ID_RE.is_match(s))
        {
            results.push(id.to_string());
        }
    }
    results.sort_unstable_by(|l, r| r.cmp(l));
    Ok(results)
}

fn lock(dir: &Path) -> Result<File> {
    let file = dir.join(".studio-storage.lock");
    safe::regular(&file)?;
    // 独占锁只在快照、校验或导出期间持有。崩溃退出由 Windows 释放，不需要删除锁文件。
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(file)
        .map_err(|_| "另一份备份操作正在进行或备份目录不可用。")
}

fn block(dir: &Path, id: &str, key: &VaultKey) -> Result<Zeroizing<Vec<u8>>> {
    if !digest(id) {
        return Err(FAIL);
    }
    let bytes = safe::read_limit(&dir.join("objects").join(format!("{id}.blk")), 2 * CHUNK)?;
    let raw = Zeroizing::new(
        key.unseal_backup(&bytes, &format!("block/{id}"), CHUNK)
            .map_err(|_| FAIL)?,
    );
    if key.object_id(&raw) != id {
        return Err(FAIL);
    }
    Ok(raw)
}

fn verify(
    dir: &Path,
    file: &StoredFile,
    key: &VaultKey,
    target: Option<(&Path, &mut Vec<PathBuf>)>,
) -> Result<()> {
    let mut hasher = Sha256::new();
    let mut len = 0;
    let mut out = if let Some((root, created)) = target {
        let dest = root.join(&file.name);
        safe::directory(dest.parent().ok_or(IO)?)?;
        let handle = safe::create(&dest)?;
        created.push(dest);
        Some(handle)
    } else {
        None
    };
    for id in &file.parts {
        let data = block(dir, id, key)?;
        let need = (file.size - len).min(CHUNK as u64);
        if data.len() as u64 != need {
            return Err(FAIL);
        }
        if let Some(f) = out.as_mut() {
            f.write_all(&data).map_err(|_| IO)?;
        }
        hasher.update(data.as_slice());
        len += need;
    }
    if len != file.size || hex::encode(hasher.finalize()) != file.sha {
        return Err(FAIL);
    }
    if let Some(f) = out {
        f.sync_all().map_err(|_| IO)?;
    }
    Ok(())
}

fn chunks(
    file: &Path,
    name: &str,
    dir: &Path,
    key: &VaultKey,
    counters: &mut Counters,
) -> Result<StoredFile> {
    let mut input = safe::open_file(file)?;
    let size = input.metadata().map_err(|_| IO)?.len();
    let mut result = StoredFile {
        name: name.to_string(),
        size,
        sha: String::new(),
        parts: Vec::new(),
        stamp: None,
    };
    let mut hash = Sha256::new();
    let mut remaining = size;
    let mut buf = Zeroizing::new(vec![0; CHUNK]);
    while remaining > 0 {
        let n = remaining.min(CHUNK as u64) as usize;
        input.read_exact(&mut buf[..n]).map_err(|_| IO)?;
        let data = &buf[..n];
        let id = key.object_id(data);
        let dst = dir.join("objects").join(format!("{id}.blk"));
        if safe::regular(&dst)?.is_none() {
            let bytes = key
                .seal_backup(data, &format!("block/{id}"))
                .map_err(|_| FAIL)?;
            safe::publish(&dst, &bytes)?;
            counters.blocks += 1;
            counters.new_bytes += bytes.len() as u64;
        } else {
            counters.reused += n as u64;
        }
        hash.update(data);
        result.parts.push(id);
        remaining -= n as u64;
    }
    result.sha = hex::encode(hash.finalize());
    Ok(result)
}

fn online_database(
    input: &Path,
    dir: &Path,
    store: impl FnOnce(&Path) -> Result<StoredFile>,
) -> Result<StoredFile> {
    let tmp = dir.join(format!("database-{}.tmp", uuid::Uuid::new_v4()));
    drop(safe::create(&tmp)?);
    let _temporary =
        ["", "-wal", "-shm", "-journal"].map(|s| safe::TempFile(safe::with_suffix(&tmp, s)));
    let from = safe::open_db(input, false)?;
    from.execute_batch("BEGIN;").map_err(|_| DB)?;
    let _: i64 = from
        .query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
        .map_err(|_| DB)?;
    {
        let mut dest = safe::open_db(&tmp, true)?;
        let start = Instant::now();
        let copy = Backup::new(&from, &mut dest).map_err(|_| DB)?;
        let mut locked = 0;
        loop {
            if start.elapsed() > Duration::from_secs(1100) {
                return Err("备份时间过长，请在当前数据库任务结束后重试。");
            }
            match copy.step(2048).map_err(|_| DB)? {
                StepResult::Done => break,
                StepResult::More => locked = 0,
                StepResult::Busy | StepResult::Locked if locked < 70 => {
                    locked += 1;
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => return Err(DB),
            }
        }
    }
    from.execute_batch("ROLLBACK;").map_err(|_| DB)?;
    drop(from);
    {
        let verified = safe::open_db(&tmp, false)?;
        let state: String = verified
            .query_row("PRAGMA quick_check(1)", [], |r| r.get(0))
            .map_err(|_| DB)?;
        if state != "ok" {
            return Err(DB);
        }
    }
    store(&tmp)
}

// 只清理已验证快照不再引用的对象，未知文件和其他导出目录完全保留。
// 有任一过期清单不能移除，就不再清理它可能依赖的旧对象。
fn prune(dir: &Path, new: &Manifest, old: &[Manifest], keep: usize) -> Result<()> {
    let retain = keep.clamp(1, 12) - 1;
    if old.len() <= retain {
        return Ok(());
    }
    let mut live = HashSet::new();
    for record in std::iter::once(new).chain(&old[..retain]) {
        live.extend(record.files.iter().flat_map(|f| f.parts.iter()));
    }
    let mut stale = HashSet::new();
    for m in &old[retain..] {
        let p = dir.join(format!("{}.snapshot", m.id));
        if safe::regular(&p)?.is_some() {
            fs::remove_file(&p).map_err(|_| IO)?;
        }
        for id in m.files.iter().flat_map(|f| f.parts.iter()) {
            if !live.contains(id) {
                stale.insert(id);
            }
        }
    }
    for id in stale {
        let p = dir.join("objects").join(format!("{id}.blk"));
        if safe::regular(&p)?.is_some() {
            fs::remove_file(&p).map_err(|_| IO)?;
        }
    }
    Ok(())
}

pub(crate) fn save(
    root: &Path,
    home: &Path,
    sqlite: &Path,
    context: &Path,
    dir: &Path,
    version: &str,
    keep: usize,
) -> Result<Value> {
    if !VERSION.is_match(version) {
        return Err("要备份的版本号无效。");
    }
    let input = sources(root, home, sqlite, context)?;
    safe::directory(dir)?;
    let _lock = lock(dir)?;
    let key = VaultKey::open_backup(dir, true).map_err(|_| KEY)?;
    let objects = dir.join("objects");
    safe::directory(&objects)?;
    let old = ids(dir)?
        .iter()
        .map(|id| manifest(dir, id, &key))
        .collect::<Result<Vec<_>>>()?;
    let mut counters = Counters::default();
    let mut files = Vec::new();
    for src in input {
        let before = safe::stamp(&src.path)?;
        if let Some(previous) = old
            .first()
            .and_then(|m| m.files.iter().find(|f| f.name == src.name))
            && previous.stamp.as_ref() == Some(&before)
        {
            verify(dir, previous, &key, None)?;
            // 校验期间已写入新的 WAL 或配置时，重新走源文件快照流程。
            if safe::stamp(&src.path)? == before {
                files.push(previous.clone());
                counters.unchanged += 1;
                counters.reused += previous.size;
                continue;
            }
        }
        let mut collect = |file: &Path| chunks(file, &src.name, dir, &key, &mut counters);
        let mut item = if src.db {
            online_database(&src.path, dir, collect)?
        } else {
            collect(&src.path)?
        };
        if safe::stamp(&src.path)? == before {
            item.stamp = Some(before);
        } else if !src.db {
            return Err("设置在备份期间发生变化，请稍后重试。");
        }
        verify(dir, &item, &key, None)?;
        files.push(item);
    }
    let created = safe::time();
    let id = format!("{created}-{}", safe::hex_id(12));
    let record = Manifest {
        schema: 1,
        id: id.clone(),
        version: version.to_owned(),
        created,
        files,
        counters,
    };
    record.validate(&id)?;
    let data = Zeroizing::new(serde_json::to_vec(&record).map_err(|_| FAIL)?);
    if data.len() > 32 * CHUNK {
        return Err("备份文件映射过大，已保留此前快照。");
    }
    let sealed = key
        .seal_backup(&data, &format!("snapshot/{id}"))
        .map_err(|_| FAIL)?;
    if sealed.len() > 16 * CHUNK {
        return Err("备份清单超过限制，已保留此前快照。");
    }
    safe::publish(&dir.join(format!("{id}.snapshot")), &sealed)?;
    let fresh = manifest(dir, &id, &key)?;
    if fresh != record {
        return Err(FAIL);
    }
    for id in fresh.files.iter().flat_map(|f| f.parts.iter()) {
        safe::regular(&objects.join(format!("{id}.blk")))?.ok_or(FAIL)?;
    }
    let _ = prune(dir, &fresh, &old, keep);
    Ok(fresh.summary())
}

pub(crate) fn inspect(dir: &Path, mode: &str, args: &Value) -> Result<Value> {
    let id = args["backup"].as_str().unwrap_or_default();
    let list = mode == "snapshots";
    if !list && !ID_RE.is_match(id) {
        return Err(ID);
    }
    if mode == "export" && args["accept"] != true {
        return Err("导出明文备份前必须确认。");
    }
    safe::guard(dir)?;
    safe::guard(&dir.join("objects"))?;
    if !dir.try_exists().map_err(|_| IO)? {
        return if list {
            Ok(json!({"items":[]}))
        } else {
            Err("尚无可用的升级快照。")
        };
    }
    let _lock = lock(dir)?;
    if list && ids(dir)?.is_empty() {
        return Ok(json!({"items":[]}));
    }
    let key = VaultKey::open_backup(dir, false).map_err(|_| KEY)?;
    if list {
        let list = ids(dir)?
            .into_iter()
            .take(12)
            .map(|v| manifest(dir, &v, &key).map(|m| m.summary()))
            .collect::<Result<Vec<_>>>()?;
        return Ok(json!({"items":list}));
    }
    let m = manifest(dir, id, &key)?;
    for f in &m.files {
        verify(dir, f, &key, None)?;
    }
    let mut result = json!({"count":m.files.len()});
    if mode == "export" {
        // 在写出第一份明文前完成全量认证，不覆盖来源或以前导出的文件。
        let output = dir.join(format!("恢复副本-{}-{}", safe::time(), safe::hex_id(8)));
        fs::create_dir(&output).map_err(|_| IO)?;
        let mut created = Vec::new();
        for f in &m.files {
            if verify(dir, f, &key, Some((&output, &mut created))).is_err() {
                // 仅移除本次新目录中清单明确对应的文件，不递归清理、不穿过链接。
                for file in created {
                    if file.parent().is_some_and(|p| safe::guard(p).is_ok())
                        && safe::regular(&file).is_ok_and(|x| x.is_some())
                    {
                        let _ = fs::remove_file(file);
                    }
                }
                return Err("无法写出完整副本。原备份未变，请检查导出目录权限与空间。");
            }
        }
        result["target"] = json!(output);
    }
    Ok(result)
}
