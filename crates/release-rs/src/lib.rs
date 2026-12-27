//! 固定站点的 WinHTTP 连接。正式版检查与用户明确提交的私有反馈使用独立入口。
pub mod feedback;
mod winhttp;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
#[cfg(not(test))]
use std::thread;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{Networking::WinHttp::WINHTTP_QUERY_LOCATION, Storage::FileSystem::*};
use winhttp::NetworkError;
#[cfg(not(test))]
use winhttp::Reply;
#[cfg(test)]
mod protocol;
#[cfg(test)]
use protocol::{Reply, thread};

const RELEASES: &str = "https://github.com/qazplm1208-tech/codex-studio/releases";
const LATEST: &str = "/repos/qazplm1208-tech/codex-studio/releases/latest";
const STATUS: &str = "studio-update-status.json";
const MAX_INFO: usize = 512 * 1024;
const MAX_SIZE: u64 = 1024 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20 * 60);

fn version(s: &str) -> Option<[u32; 4]> {
    let (s, build) = match s.split_once("-c") {
        None => (s, 0),
        Some((main, b)) => {
            if b.is_empty()
                || b.len() > 6
                || b.starts_with('0')
                || !b.bytes().all(|c| c.is_ascii_digit())
            {
                return None;
            }
            (main, b.parse().ok()?)
        }
    };
    let mut parsed = [0, 0, 0, build];
    let mut items = s.split('.');
    for slot in parsed.iter_mut().take(3) {
        let v = items.next()?;
        if v.is_empty() || v.len() > 5 || !v.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *slot = v.parse().ok()?;
        if slot.to_string() != v {
            return None;
        }
    }
    items.next().is_none().then_some(parsed)
}

pub fn newer(v: &str, current: &str) -> bool {
    matches!((version(v),version(current)),(Some(a),Some(b)) if a>b)
}

fn names(v: &str) -> (String, String, String) {
    let name = format!("Codex-Studio-Setup-{v}-x64.exe");
    let page = format!("{RELEASES}/tag/v{v}");
    let url = format!("{RELEASES}/download/v{v}/{name}");
    (name, page, url)
}

fn header(release: &Value) -> Option<&str> {
    if release["draft"] != false || release["prerelease"] != false {
        return None;
    }
    let v = release["tag_name"].as_str()?.strip_prefix('v')?;
    version(v)?;
    if release["html_url"] != format!("{RELEASES}/tag/v{v}") {
        return None;
    }
    Some(v)
}

fn valid_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn candidate(release: &Value, current: &str) -> Option<Value> {
    let v = header(release)?;
    if !newer(v, current) {
        return None;
    }
    let (name, page, url) = names(v);
    let mut items = release["assets"]
        .as_array()?
        .iter()
        .filter(|a| a["name"] == name);
    let first = items.next()?;
    if items.next().is_some()
        || first["state"] != "uploaded"
        || first["browser_download_url"] != url
    {
        return None;
    }
    let size = first["size"].as_u64()?;
    let digest = first["digest"].as_str()?.to_ascii_lowercase();
    let sha = digest.strip_prefix("sha256:")?;
    if !(1..MAX_SIZE).contains(&size) || !valid_hash(sha) {
        return None;
    }
    Some(json!({"version":v,"name":name,"page":page,"url":url,"size":size,"sha":sha}))
}

fn exact(value: &Value) -> bool {
    let Some(v) = value["version"].as_str() else {
        return false;
    };
    if version(v).is_none() {
        return false;
    }
    let (n, p, u) = names(v);
    value["name"] == n
        && value["url"] == u
        && value["page"] == p
        && value["size"]
            .as_u64()
            .is_some_and(|n| (1..MAX_SIZE).contains(&n))
        && value["sha"].as_str().is_some_and(valid_hash)
}

fn regular(info: &fs::Metadata) -> bool {
    !info.is_symlink() && info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
}

fn guard_dir(dir: &Path) -> bool {
    dir.is_absolute()
        && dir.ancestors().all(|d| match fs::symlink_metadata(d) {
            Ok(m) => m.is_dir() && regular(&m),
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        })
}

fn plain(path: &Path) -> Option<File> {
    let f = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let m = f.metadata().ok()?;
    (regular(&m) && m.is_file()).then_some(f)
}

fn digest_matches(file: &Path, info: &Value) -> bool {
    if !exact(info) || !file.parent().is_some_and(guard_dir) {
        return false;
    }
    let Some(mut stream) = plain(file) else {
        return false;
    };
    if !stream
        .metadata()
        .is_ok_and(|m| m.len() == info["size"].as_u64().unwrap_or(0))
    {
        return false;
    }
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hash.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    info["sha"] == format!("{:x}", hash.finalize())
}

pub fn verified(file: &Path, info: &Value) -> bool {
    file.file_name().and_then(|name| name.to_str()) == info["name"].as_str()
        && digest_matches(file, info)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn track(
    store: &Path,
    current: &str,
    attempt: u8,
    result: &std::result::Result<(String, Option<Value>), CheckError>,
) {
    if !guard_dir(store) || fs::create_dir_all(store).is_err() || !guard_dir(store) {
        return;
    }
    let path = store.join(STATUS);
    let mut old = Value::Null;
    if let Ok(m) = fs::symlink_metadata(&path) {
        if !regular(&m) || !m.is_file() {
            return;
        }
        if m.len() <= 12000 {
            let mut bytes = Vec::new();
            if plain(&path).is_some_and(|f| f.take(12001).read_to_end(&mut bytes).is_ok()) {
                if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                    if v["schema"] == 1 {
                        old = v;
                    }
                }
            }
        }
    }
    let checked = now();
    let (latest, success, state, reason) = match result {
        Ok((v, info)) => (
            Some(v.as_str()),
            Some(checked),
            if info.is_some() {
                "available"
            } else {
                "current"
            },
            None,
        ),
        Err(e) => (
            old["latest"].as_str().filter(|v| version(v).is_some()),
            old["lastSuccess"].as_u64(),
            e.kind,
            Some(e.message.as_str()),
        ),
    };
    let data = json!({"schema":1,"installed":current,"checked":checked,"lastSuccess":success,"latest":latest,"attempt":attempt,"result":state,"reason":reason});
    let tmp = store.join(format!("{}.{}", STATUS, uuid::Uuid::new_v4().simple()));
    if let Ok(mut f) = File::create_new(&tmp) {
        let ok = serde_json::to_writer(&mut f, &data).is_ok() && f.sync_all().is_ok();
        drop(f);
        if !ok || fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
}

#[derive(Debug)]
struct CheckError {
    kind: &'static str,
    message: String,
    retry: bool,
}
impl CheckError {
    fn metadata(msg: &str) -> Self {
        Self {
            kind: "metadata",
            message: msg.into(),
            retry: false,
        }
    }
}
impl From<NetworkError> for CheckError {
    fn from(e: NetworkError) -> Self {
        let timeout = e.0 == 12002;
        Self {
            kind: if timeout { "timeout" } else { "network" },
            message: if timeout {
                "检查更新超时。".into()
            } else {
                format!(
                    "无法访问 GitHub，请检查网络或系统代理。Windows 代码 {}",
                    e.0
                )
            },
            retry: matches!(e.0, 12002 | 12007 | 12029 | 12030 | 12031 | 12032 | 12152),
        }
    }
}

fn lookup(current: &str, timeout: i32) -> Result<(String, Option<Value>), CheckError> {
    let started = Instant::now();
    let agent = format!("CodexStudio-Windows/{current}");
    let response = Reply::query(
        "api.github.com",
        LATEST,
        &agent,
        "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n",
        timeout,
    )?;
    let code = response.status()?;
    if code != 200 {
        return Err(CheckError {
            kind: "http",
            message: format!("GitHub 返回状态 {code}。"),
            retry: matches!(code, 408 | 500 | 502 | 503 | 504),
        });
    }
    let limit = CheckError::metadata("版本信息过大。");
    let length = response.length()?;
    if length.is_some_and(|n| n > MAX_INFO as u64) {
        return Err(limit);
    }
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16384];
    loop {
        if started.elapsed() > Duration::from_millis(timeout as u64) {
            return Err(NetworkError(12002).into());
        }
        let n = response.read_chunk(&mut chunk)?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > MAX_INFO {
            return Err(limit);
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    if length.is_some_and(|n| n != bytes.len() as u64) {
        return Err(CheckError::metadata("版本信息长度与传输记录不符。"));
    }
    let data: Value = serde_json::from_slice(&bytes)
        .map_err(|_| CheckError::metadata("正式版信息不是有效的 JSON。"))?;
    let v = header(&data).ok_or_else(|| CheckError::metadata("正式版的来源或版本不匹配。"))?;
    if !newer(v, current) {
        return Ok((v.into(), None));
    }
    let info = candidate(&data, current).ok_or_else(|| CheckError {
        kind: "incomplete",
        message: "正式安装器名称、大小、来源或摘要不匹配。".into(),
        retry: false,
    })?;
    Ok((v.into(), Some(info)))
}

pub fn check(store: &Path, current: &str) -> Result<Option<Value>, String> {
    if version(current).is_none() {
        return Err("当前版本号无效。".into());
    }
    for (index, delay) in [0, 2500, 8000].into_iter().enumerate() {
        if delay > 0 {
            thread::sleep(Duration::from_millis(delay));
        }
        let result = lookup(current, if index == 0 { 4500 } else { 11000 });
        track(store, current, index as u8 + 1, &result);
        match result {
            Ok((_, candidate)) => return Ok(candidate),
            Err(e) if e.retry && index < 2 => continue,
            Err(e) => return Err(e.message),
        }
    }
    unreachable!()
}

// 跳转只接受严格的 ASCII HTTPS 来源。地址中的端口、用户名、凭据、片段和反斜杠均不接受。
fn endpoint<'a>(url: &'a str, origin: &str) -> Option<(&'a str, &'a str)> {
    if url.len() > 16384
        || !url.bytes().all(|c| (33..=126).contains(&c))
        || url.contains(['#', '\\'])
    {
        return None;
    }
    let body = url.strip_prefix("https://")?;
    let split = body.find('/')?;
    let (host, path) = body.split_at(split);
    if host == "github.com" && url == origin
        || matches!(
            host,
            "release-assets.githubusercontent.com"
                | "objects.githubusercontent.com"
                | "github-releases.githubusercontent.com"
        )
    {
        Some((host, path))
    } else {
        None
    }
}

fn net_error(e: NetworkError) -> String {
    format!(
        "读取 GitHub 安装器失败，请检查网络或系统代理。Windows 代码 {}",
        e.0
    )
}

fn receive(
    current: &str,
    info: &Value,
    progress: &mut impl FnMut(u64, u64) -> bool,
    started: Instant,
) -> Result<Reply, String> {
    let original = info["url"].as_str().ok_or("缺少安装包地址。")?;
    let length = info["size"].as_u64().ok_or("缺少安装包长度。")?;
    let mut url = original.to_owned();
    let mut retries = 0;
    let agent = format!("CodexStudio-Windows/{current}");
    for n in 0..=4 {
        let (host, path) = endpoint(&url, original).ok_or("下载跳转目标不受信任。")?;
        let response = loop {
            if !progress(0, length) {
                return Err("已取消下载。".into());
            }
            if started.elapsed() > TIMEOUT {
                return Err("下载超时。".into());
            }
            match Reply::query(
                host,
                path,
                &agent,
                "Accept: application/octet-stream\r\n",
                20000,
            ) {
                Ok(r)
                    if retries == 0
                        && matches!(
                            r.status().map_err(net_error)?,
                            408 | 500 | 502 | 503 | 504
                        ) =>
                {
                    retries += 1;
                    thread::sleep(Duration::from_millis(600));
                }
                Ok(r) => break r,
                Err(e)
                    if retries == 0
                        && matches!(e.0, 12002 | 12007 | 12029 | 12030 | 12031 | 12032 | 12152) =>
                {
                    retries += 1;
                    thread::sleep(Duration::from_millis(600));
                }
                Err(e) => return Err(net_error(e)),
            }
        };
        let code = response.status().map_err(net_error)?;
        if matches!(code, 301 | 302 | 303 | 307 | 308) {
            if n == 4 {
                break;
            }
            let next = response
                .header(WINHTTP_QUERY_LOCATION)
                .map_err(net_error)?
                .ok_or("GitHub 转发目标为空。")?;
            url = if next.starts_with('/') && !next.starts_with("//") {
                format!("https://{host}{next}")
            } else {
                next
            };
            continue;
        }
        if code != 200 {
            return Err(format!("下载服务返回状态 {code}。"));
        }
        if response
            .length()
            .map_err(net_error)?
            .is_some_and(|n| n != length)
        {
            return Err("安装器长度与发布记录不符。".into());
        }
        return Ok(response);
    }
    Err("安装器跳转次数超出上限。".into())
}

fn reuse(
    base: &Path,
    info: &Value,
    notify: &mut impl FnMut(u64, u64) -> bool,
) -> Result<Option<PathBuf>, String> {
    let name = info["name"].as_str().ok_or("无效的安装器名称。")?;
    let size = info["size"].as_u64().ok_or("无效的安装器大小。")?;
    for item in fs::read_dir(base)
        .map_err(|_| "读取安装器缓存目录失败。")?
        .flatten()
    {
        let Some(leaf) = item.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(tail) = leaf.strip_prefix("release-") else {
            continue;
        };
        if tail.len() != 6
            || !tail
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            continue;
        }
        if !notify(0, size) {
            return Err("已取消下载。".into());
        }
        let path = item.path().join(name);
        if verified(&path, info) {
            if !notify(size, size) {
                return Err("已取消下载。".into());
            }
            return Ok(Some(path));
        }
    }
    Ok(None)
}

pub fn download(
    store: &Path,
    current: &str,
    info: &Value,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<PathBuf, String> {
    let v = info["version"].as_str().ok_or("缺少正式版本号。")?;
    if !newer(v, current) || !exact(info) {
        return Err("发布信息无效或不是新版本。".into());
    }
    let size = info["size"].as_u64().ok_or("安装器大小无效。")?;
    if !progress(0, size) {
        return Err("已取消下载。".into());
    }
    let base = store.join("studio-updates");
    if !guard_dir(&base) {
        return Err("安装器缓存目录含链接或无法访问。".into());
    }
    fs::create_dir_all(&base).map_err(|_| "创建安装器缓存目录失败。")?;
    if !guard_dir(&base) {
        return Err("安装器缓存目录发生变化。".into());
    }
    if let Some(file) = reuse(&base, info, &mut progress)? {
        return Ok(file);
    }
    let started = Instant::now();
    let response = receive(current, info, &mut progress, started)?;
    write_verified(&base, info, &mut progress, started, |data| {
        response.read_chunk(data).map_err(net_error)
    })
}

// 仅在固定来源返回成功响应后分配本次下载目录。独立的写入过程可在不联网时测试截断、取消与错误。
fn write_verified(
    base: &Path,
    info: &Value,
    progress: &mut impl FnMut(u64, u64) -> bool,
    started: Instant,
    mut read: impl FnMut(&mut [u8]) -> Result<usize, String>,
) -> Result<PathBuf, String> {
    if !exact(info) || !guard_dir(base) {
        return Err("安装器信息或下载目录已变化。".into());
    }
    let size = info["size"].as_u64().ok_or("安装器记录大小无效。")?;
    let dir = base.join(format!(
        "release-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..6]
    ));
    fs::create_dir(&dir).map_err(|_| "无法建立新的下载目录。")?;
    let part = dir.join("setup.part");
    let file = dir.join(info["name"].as_str().ok_or("安装器文件名无效。")?);
    let mut created = false;
    let result = (|| -> Result<(), String> {
        if !guard_dir(&dir) {
            return Err("下载目录已变化。".into());
        }
        let mut temp = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&part)
            .map_err(|_| "无法创建下载文件。")?;
        created = true;
        let mut count = 0u64;
        let mut last = Instant::now();
        let mut data = vec![0u8; 256 * 1024];
        loop {
            if started.elapsed() > TIMEOUT {
                return Err("下载超时。".into());
            }
            let amount = read(&mut data)?;
            if amount > data.len() {
                return Err("读取的分块长度异常。".into());
            }
            if amount == 0 {
                break;
            }
            count += amount as u64;
            if count > size {
                return Err("文件大于正式版记录中的大小。".into());
            }
            temp.write_all(&data[..amount])
                .map_err(|_| "无法写入安装器。请检查磁盘空间。")?;
            // 只有长度与完整摘要都一致后才报告一次 100%，避免先把不完整下载标为成功。
            if count < size && last.elapsed() > Duration::from_millis(180) {
                if !progress(count, size) {
                    return Err("已取消下载。".into());
                }
                last = Instant::now();
            }
        }
        temp.sync_all().map_err(|_| "写入安装器失败。")?;
        drop(temp);
        if count != size || !digest_matches(&part, info) {
            return Err("安装器摘要或长度不匹配，已停止。".into());
        }
        if !progress(size, size) {
            return Err("已取消下载。".into());
        }
        if !guard_dir(&dir) || file.exists() {
            return Err("安装器输出位置已变化。".into());
        }
        // 不允许覆盖并发写入的同名文件，包括检查后才创建的文件。
        let wide = |s: &Path| s.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
        if unsafe {
            MoveFileExW(
                wide(&part).as_ptr(),
                wide(&file).as_ptr(),
                MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err("无法保存安装器，目标可能已被占用。".into());
        }
        Ok(())
    })();
    if result.is_err() && guard_dir(&dir) {
        if created && fs::symlink_metadata(&part).is_ok_and(|m| regular(&m) && m.is_file()) {
            let _ = fs::remove_file(&part);
        }
        let _ = fs::remove_dir(&dir);
    }
    result?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    const CURRENT: &str = "0.177.4-c7";
    fn fixture() -> Value {
        let (n, p, u) = names("0.177.4-c8");
        let payload = b"release demo";
        json!({"draft":false,"prerelease":false,"html_url":p,"tag_name":"v0.177.4-c8",
            "assets":[{"name":n,"browser_download_url":u,"state":"uploaded","size":payload.len(),
            "digest":format!("sha256:{:x}",Sha256::digest(payload))}]})
    }
    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "StudioReleaseTest-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }
    #[test]
    fn compare_versions() {
        assert!(newer("0.177.4-c10", CURRENT));
        assert!(newer("1.0.0", CURRENT));
        for v in [
            "0.0177.4-c8",
            "0.177.4",
            "0.177.4-c08",
            "0.177.4-c0",
            "0.177.4-c8\n",
            "1.0",
        ] {
            assert!(!newer(v, CURRENT));
        }
    }
    #[test]
    fn reject_other_sources() {
        let meta = fixture();
        let item = candidate(&meta, CURRENT).unwrap();
        assert!(exact(&item));
        assert!(candidate(&meta, "0.177.4-c8").is_none());
        for field in ["draft", "prerelease"] {
            let mut other = meta.clone();
            other[field] = json!(true);
            assert!(candidate(&other, CURRENT).is_none());
        }
        for key in ["name", "browser_download_url", "state", "digest", "size"] {
            let mut malformed = meta.clone();
            malformed["assets"][0][key] = Value::Null;
            assert!(candidate(&malformed, CURRENT).is_none());
        }
        let mut duplicate = meta.clone();
        duplicate["assets"]
            .as_array_mut()
            .unwrap()
            .push(meta["assets"][0].clone());
        assert!(candidate(&duplicate, CURRENT).is_none());
        let original = item["url"].as_str().unwrap();
        assert!(endpoint(original, original).is_some());
        assert!(
            endpoint(
                "https://release-assets.githubusercontent.com/d?signature=sample",
                original
            )
            .is_some()
        );
        for u in [
            "https://github.com/other/repo",
            "https://github.com.invalid/repo",
            "https://unknown.invalid/x",
            "http://objects.githubusercontent.com/x",
            "https://user@release-assets.githubusercontent.com/x",
            "https://objects.githubusercontent.com:443/x",
            "https://objects.githubusercontent.com/x#frag",
        ] {
            assert!(endpoint(u, original).is_none());
        }
    }
    #[test]
    fn local_reuse_and_cancel() {
        let info = candidate(&fixture(), CURRENT).unwrap();
        let store = temp();
        let base = store.join("studio-updates");
        let dir = base.join("release-T98zQ0");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(info["name"].as_str().unwrap());
        fs::write(&file, b"release demo").unwrap();
        assert!(verified(&file, &info));
        assert_eq!(download(&store, CURRENT, &info, |_, _| true).unwrap(), file);
        assert!(download(&store, CURRENT, &info, |_, _| false).is_err());
        assert!(download(&store, "0.177.4-c8", &info, |_, _| true).is_err());
        fs::write(&file, b"release test").unwrap();
        assert!(!verified(&file, &info));
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
        fs::remove_dir(base).unwrap();
        fs::remove_dir(store).unwrap();
    }
    #[test]
    fn stream_failures_are_not_reused() {
        let item = candidate(&fixture(), CURRENT).unwrap();
        let store = temp();
        let run = |payload: &[u8], abort: bool, fail: bool, started: Instant| {
            let mut reader = std::io::Cursor::new(payload);
            write_verified(
                &store,
                &item,
                &mut |done, _| !(abort && done > 0),
                started,
                |buf| {
                    if fail && reader.position() >= 4 {
                        return Err("合成传输中断。".into());
                    }
                    reader.read(&mut buf[..4]).map_err(|_| "读取失败。".into())
                },
            )
        };
        let now = Instant::now();
        for (bytes, cancel, broken, started) in [
            (&b"release dem"[..], false, false, now),
            (&b"release demo!"[..], false, false, now),
            (&b"release DEMO"[..], false, false, now),
            (&b"release demo"[..], true, false, now),
            (&b"release demo"[..], false, true, now),
            (
                &b"release demo"[..],
                false,
                false,
                now - TIMEOUT - Duration::from_secs(1),
            ),
        ] {
            assert!(run(bytes, cancel, broken, started).is_err());
            assert_eq!(fs::read_dir(&store).unwrap().count(), 0);
        }
        let file = run(b"release demo", false, false, now).unwrap();
        assert!(verified(&file, &item));
        fs::remove_file(&file).unwrap();
        fs::remove_dir(file.parent().unwrap()).unwrap();
        fs::remove_dir(&store).unwrap();
    }

    #[test]
    fn stale_status_keeps_success() {
        let store = temp();
        track(&store, CURRENT, 1, &Ok((CURRENT.into(), None)));
        let file = store.join(STATUS);
        let prior: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        track(&store, CURRENT, 2, &Err(NetworkError(12002).into()));
        let next: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert!(prior["lastSuccess"].is_number());
        assert_eq!(prior["lastSuccess"], next["lastSuccess"]);
        assert_eq!(prior["latest"], next["latest"]);
        assert_eq!(next["result"], "timeout");
        fs::remove_file(file).unwrap();
        fs::remove_dir(store).unwrap();
    }
    #[test]
    #[ignore = "仅匿名访问公开仓库元数据，不下载文件"]
    fn public_metadata() {
        let _allow = super::protocol::allow_metadata();
        let store = temp();
        let found = check(&store, "0.177.4-c1").unwrap().unwrap();
        assert!(exact(&found));
        assert!(
            check(&store, found["version"].as_str().unwrap())
                .unwrap()
                .is_none()
        );
        println!(
            "已核对 GitHub 最新正式版，版本 {}，字节 {}。",
            found["version"], found["size"]
        );
        fs::remove_file(store.join(STATUS)).unwrap();
        fs::remove_dir(store).unwrap();
    }
}
