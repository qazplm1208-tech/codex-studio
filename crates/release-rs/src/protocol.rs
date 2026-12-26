//! 旧版发布检查、重试与缓存复用的离线回归。使用与生产相同的候选解析、状态机和落盘校验。
//! 本模块仅在 cargo test 中链接。没有预设的请求一律失败，不会转成真实下载。
use super::{
    LATEST, NetworkError, RELEASES, STATUS, candidate, check, download, exact, guard_dir, names,
    newer, verified, winhttp,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::VecDeque,
    env, fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    time::Duration,
};
use windows_sys::Win32::Networking::WinHttp::*;

const VERSION: &str = "0.177.4-c8";
const NEXT: &str = "0.177.4-c9";
const DATA: &str = "这是本机离线传输材料，不是可执行文件。";
const CDN: &str = "https://release-assets.githubusercontent.com/studio/release-test";
type Network<T> = Result<T, NetworkError>;
struct Mock {
    status: u16,
    data: RefCell<Cursor<Vec<u8>>>,
    size: Option<u64>,
    location: Option<String>,
}
impl Mock {
    fn new(payload: impl AsRef<[u8]>) -> Self {
        let bytes = payload.as_ref();
        Self {
            status: 200,
            data: RefCell::new(Cursor::new(bytes.to_vec())),
            size: Some(bytes.len() as u64),
            location: None,
        }
    }
    fn redirect(to: &str) -> Self {
        Self {
            status: 302,
            location: Some(to.to_owned()),
            ..Self::new([])
        }
    }
    fn error(status: u16) -> Self {
        Self {
            status,
            ..Self::new([])
        }
    }
}

struct Request(String, Network<Mock>);
fn meta(reply: Network<Mock>) -> Request {
    Request(format!("https://api.github.com{LATEST}"), reply)
}
fn release(reply: Mock) -> Request {
    Request(names(NEXT).2, Ok(reply))
}
fn response() -> Request {
    meta(Ok(Mock::new(fixture().to_string())))
}
struct Script {
    requests: VecDeque<Request>,
    delays: Vec<Duration>,
}
enum Mode {
    None,
    Metadata,
    Local(Script),
}
thread_local! {static MODE:RefCell<Mode>=const{RefCell::new(Mode::None)};}

pub(super) struct Scope;
impl Drop for Scope {
    fn drop(&mut self) {
        MODE.with(|v| *v.borrow_mut() = Mode::None);
    }
}
pub(super) fn allow_metadata() -> Scope {
    MODE.with(|v| *v.borrow_mut() = Mode::Metadata);
    Scope
}
fn scenario<T>(items: Vec<Request>, f: impl FnOnce() -> T) -> (T, Vec<Duration>) {
    let _scope = Scope;
    MODE.with(|v| {
        *v.borrow_mut() = Mode::Local(Script {
            requests: items.into(),
            delays: Vec::new(),
        })
    });
    let value = f();
    let delays = MODE.with(|v| {
        let state = v.borrow();
        let Mode::Local(script) = &*state else {
            panic!("本地传输脚本已丢失")
        };
        assert!(script.requests.is_empty(), "预期的请求没有执行");
        script.delays.clone()
    });
    (value, delays)
}

pub(super) mod thread {
    use super::*;
    pub(crate) fn sleep(period: Duration) {
        MODE.with(|state| match &mut *state.borrow_mut() {
            Mode::Local(script) => script.delays.push(period),
            Mode::Metadata => std::thread::sleep(period),
            Mode::None => panic!("未声明的网络重试"),
        });
    }
}

enum Response {
    Local(Mock),
    Remote(winhttp::Reply),
}
pub(super) struct Reply(Response);
impl Reply {
    pub(super) fn query(
        host: &str,
        path: &str,
        agent: &str,
        headers: &str,
        timeout: i32,
    ) -> Network<Self> {
        MODE.with(|state| match &mut *state.borrow_mut() {
            Mode::None => panic!("本次单元测试不应发网络请求"),
            Mode::Metadata => {
                assert_eq!(host, "api.github.com");
                assert_eq!(path, LATEST);
                winhttp::Reply::query(host, path, agent, headers, timeout)
                    .map(Response::Remote)
                    .map(Self)
            }
            Mode::Local(script) => {
                let Request(expected, response) =
                    script.requests.pop_front().expect("发现未授权的附加请求");
                assert_eq!(expected, format!("https://{host}{path}"));
                assert!(timeout > 0 && timeout <= 20000);
                assert_eq!(agent, format!("CodexStudio-Windows/{VERSION}"));
                let fields = if host == "api.github.com" {
                    "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
                } else {
                    "Accept: application/octet-stream\r\n"
                };
                // 无 Cookie、Authorization、令牌或可从外部追加的任意请求头。
                assert_eq!(headers, fields);
                response.map(Response::Local).map(Self)
            }
        })
    }
    pub(super) fn status(&self) -> Network<u16> {
        match &self.0 {
            Response::Local(m) => Ok(m.status),
            Response::Remote(r) => r.status(),
        }
    }
    pub(super) fn length(&self) -> Network<Option<u64>> {
        match &self.0 {
            Response::Local(m) => Ok(m.size),
            Response::Remote(r) => r.length(),
        }
    }
    pub(super) fn header(&self, id: u32) -> Network<Option<String>> {
        assert_eq!(id, WINHTTP_QUERY_LOCATION);
        match &self.0 {
            Response::Local(m) => Ok(m.location.clone()),
            Response::Remote(r) => r.header(id),
        }
    }
    pub(super) fn read_chunk(&self, data: &mut [u8]) -> Network<usize> {
        match &self.0 {
            Response::Remote(r) => r.read_chunk(data),
            Response::Local(m) => {
                // 刻意将 UTF-8 汉字切在分块中间。
                let max = data.len().min(43);
                m.data
                    .borrow_mut()
                    .read(&mut data[..max])
                    .map_err(|_| NetworkError(12152))
            }
        }
    }
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = env::temp_dir().join(format!(
            "studio-release-fixture-{}",
            uuid::Uuid::new_v4().simple()
        ));
        assert!(guard_dir(&dir));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn state(&self) -> Value {
        serde_json::from_slice(&fs::read(self.0.join(STATUS)).unwrap()).unwrap()
    }
    fn empty(&self) {
        let cache = self.0.join("studio-updates");
        assert!(
            !cache.exists() || fs::read_dir(cache).unwrap().count() == 0,
            "错误或取消后不应遗留安装器或下载片段"
        );
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if self.0.parent() != Some(env::temp_dir().as_path()) || !guard_dir(&self.0) {
            return;
        }
        let _ = fs::remove_file(self.0.join(STATUS));
        let cache = self.0.join("studio-updates");
        if guard_dir(&cache)
            && let Ok(list) = fs::read_dir(&cache)
        {
            for item in list.flatten() {
                let dir = item.path();
                if !guard_dir(&dir) || !item.file_name().to_string_lossy().starts_with("release-") {
                    continue;
                }
                let _ = fs::remove_file(dir.join(names(NEXT).0));
                let _ = fs::remove_dir(dir);
            }
            let _ = fs::remove_dir(cache);
        }
        let _ = fs::remove_dir(&self.0);
    }
}
fn fixture() -> Value {
    let (name, page, url) = names(NEXT);
    json!({"draft":false,"prerelease":false,"tag_name":format!("v{NEXT}"),"html_url":page,
       "assets":[{"name":name,"browser_download_url":url,"state":"uploaded","size":DATA.len(),
           "digest":format!("sha256:{:x}",Sha256::digest(DATA.as_bytes()))}]})
}

#[test]
fn system_proxy_and_anonymous_transport() {
    assert_eq!(winhttp::SYSTEM_PROXY, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY);
    assert_eq!(winhttp::AUTOLOGON, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH);
    for flag in [
        WINHTTP_DISABLE_COOKIES,
        WINHTTP_DISABLE_AUTHENTICATION,
        WINHTTP_DISABLE_REDIRECTS,
    ] {
        assert_ne!(winhttp::DISABLE & flag, 0);
    }
    assert_ne!(winhttp::REQUEST_FLAGS & WINHTTP_FLAG_SECURE, 0);
    assert_ne!(winhttp::REQUEST_FLAGS & WINHTTP_FLAG_REFRESH, 0);
}

#[test]
fn release_is_unambiguous_and_current() {
    assert!(newer("0.177.4-c10", "0.177.4-c9"));
    assert!(newer("0.178.0", VERSION));
    for invalid in [
        "0.177.3-c57",
        "0.177.5-beta",
        "0.177.4-c02",
        VERSION,
        "0.177.4-c9/../../x",
    ] {
        assert!(!newer(invalid, VERSION));
    }
    let release = fixture();
    assert!(candidate(&release, VERSION).is_some());
    for (key, bad) in [
        ("draft", json!(true)),
        ("prerelease", json!(true)),
        ("tag_name", json!("v0.177.4-c8")),
        ("tag_name", json!("v0.177.4-c9/../../x")),
        ("html_url", json!("https://example.invalid/")),
        ("assets", json!([])),
        (
            "assets",
            json!([release["assets"][0], release["assets"][0]]),
        ),
    ] {
        let mut broken = release.clone();
        broken[key] = bad;
        assert!(candidate(&broken, VERSION).is_none());
    }
    for (key, v) in [
        ("name", json!("setup.exe")),
        ("state", json!("starter")),
        ("digest", Value::Null),
        ("size", json!(0)),
        ("size", json!(1u64 << 31)),
        ("size", json!(1u64 << 30)),
        ("digest", json!("sha256:not-a-digest")),
        (
            "browser_download_url",
            json!("https://example.invalid/fake.exe"),
        ),
    ] {
        let mut broken = release.clone();
        broken["assets"][0][key] = v;
        assert!(candidate(&broken, VERSION).is_none());
    }
}

#[test]
fn retry_status_and_reuse_after_confirmation() {
    let dir = Temp::new();
    let (info, wait) = scenario(
        vec![
            meta(Err(NetworkError(12029))),
            meta(Ok(Mock::error(502))),
            response(),
        ],
        || check(&dir.0, VERSION).unwrap().unwrap(),
    );
    assert_eq!(
        wait,
        [Duration::from_millis(2500), Duration::from_millis(8000)]
    );
    assert!(exact(&info));
    let success = dir.state();
    assert_eq!(success["attempt"], 3);
    assert_eq!(success["result"], "available");
    assert_eq!(success["latest"], NEXT);
    assert!(success["lastSuccess"].is_number());
    assert!(newer(success["latest"].as_str().unwrap(), VERSION));
    let _ = scenario(vec![meta(Ok(Mock::new("不是 JSON")))], || {
        assert!(check(&dir.0, VERSION).is_err())
    });
    let last = dir.state();
    assert_eq!(last["result"], "metadata");
    assert_eq!(last["lastSuccess"], success["lastSuccess"]);
    assert_eq!(last["latest"], NEXT);
    // 检查后未确认和只读发行说明都不调用下载。
    assert_eq!(info["page"], format!("{RELEASES}/tag/v{NEXT}"));
    dir.empty();
    let verified_download = |path: &Path| {
        let mut completed = 0;
        let result = download(path, VERSION, &info, |n, total| {
            if n == total {
                completed += 1;
            }
            true
        })
        .unwrap();
        assert_eq!(completed, 1);
        assert!(verified(&result, &info));
        assert_eq!(fs::read(&result).unwrap(), DATA.as_bytes());
        result
    };
    let (file, _) = scenario(
        vec![
            release(Mock::redirect(CDN)),
            Request(CDN.to_owned(), Ok(Mock::new(DATA))),
        ],
        || verified_download(&dir.0),
    );
    let (again, _) = scenario(Vec::new(), || verified_download(&dir.0));
    assert_eq!(file, again);
    fs::write(&file, vec![0u8; DATA.len()]).unwrap();
    let (fresh, _) = scenario(vec![release(Mock::new(DATA))], || verified_download(&dir.0));
    assert_ne!(fresh, file);
    assert!(!verified(&file, &info));
}

#[test]
fn malformed_metadata_never_produces_an_offer() {
    let dir = Temp::new();
    let cases = [
        Mock::error(404),
        Mock::new("{"),
        Mock::new("x".repeat(530_000)),
        Mock {
            size: None,
            ..Mock::new("x".repeat(530_000))
        },
        Mock {
            size: Some(9),
            ..Mock::new(fixture().to_string())
        },
        Mock::redirect("https://example.invalid/release"),
    ];
    for response in cases {
        let (_, wait) = scenario(vec![meta(Ok(response))], || {
            assert!(check(&dir.0, VERSION).is_err())
        });
        assert!(wait.is_empty());
        dir.empty();
    }
    for (error, kind) in [(12002, "timeout"), (12029, "network")] {
        let steps = (0..3).map(|_| meta(Err(NetworkError(error)))).collect();
        let (_, wait) = scenario(steps, || assert!(check(&dir.0, VERSION).is_err()));
        assert_eq!(wait.len(), 2);
        let state = dir.state();
        assert_eq!(state["result"], kind);
        assert_eq!(state["attempt"], 3);
        assert_eq!(state["lastSuccess"], Value::Null);
        dir.empty();
    }
    let mut same = fixture();
    same["tag_name"] = json!(format!("v{VERSION}"));
    same["html_url"] = json!(names(VERSION).1);
    let _ = scenario(vec![meta(Ok(Mock::new(same.to_string())))], || {
        assert!(check(&dir.0, VERSION).unwrap().is_none())
    });
    assert_eq!(dir.state()["result"], "current");
    assert_eq!(dir.state()["latest"], VERSION);
    dir.empty();
}

#[test]
fn disallowed_redirects_no_side_effects() {
    let item = candidate(&fixture(), VERSION).unwrap();
    let dir = Temp::new();
    for plain in [
        "https://github.com.example.invalid/resource",
        "http://objects.githubusercontent.com/foo",
        "https://user@release-assets.githubusercontent.com/foo",
        "//objects.githubusercontent.com/foo",
        "https://github.com/another/repository",
        "https://release-assets.githubusercontent.com:44/resource",
        "https://objects.githubusercontent.com/foo#fragment",
        "https://objects.githubusercontent.com/foo\r\nHeader: extra",
        "http://127.0.0.1/test",
    ] {
        let (answer, _) = scenario(vec![release(Mock::redirect(plain))], || {
            download(&dir.0, VERSION, &item, |_, _| true)
        });
        assert!(answer.is_err());
        dir.empty();
    }
    let mut loopback = vec![release(Mock::redirect(CDN))];
    for _ in 0..4 {
        loopback.push(Request(CDN.to_string(), Ok(Mock::redirect(CDN))));
    }
    let (answer, _) = scenario(loopback, || download(&dir.0, VERSION, &item, |_, _| true));
    assert!(answer.is_err());
    dir.empty();
}

#[test]
fn failed_or_cancelled_transfers_leave_no_files() {
    let info = candidate(&fixture(), VERSION).unwrap();
    let dir = Temp::new();
    for packet in [
        Mock::new(vec![88u8; DATA.len()]),
        Mock::new(&DATA.as_bytes()[1..]),
        Mock {
            size: None,
            ..Mock::new([])
        },
        Mock::error(404),
    ] {
        let (answer, _) = scenario(vec![release(packet)], || {
            download(&dir.0, VERSION, &info, |_, _| true)
        });
        assert!(answer.is_err());
        dir.empty();
    }
    let (_, wait) = scenario(
        vec![release(Mock::error(502)), release(Mock::error(502))],
        || assert!(download(&dir.0, VERSION, &info, |_, _| true).is_err()),
    );
    assert_eq!(wait, [Duration::from_millis(600)]);
    dir.empty();
    let (cancel, _) = scenario(vec![release(Mock::new(DATA))], || {
        download(&dir.0, VERSION, &info, |n, _| n == 0)
    });
    assert!(cancel.unwrap_err().contains("取消"));
    dir.empty();
    let _ = scenario(Vec::new(), || {
        assert!(download(&dir.0, VERSION, &info, |_, _| false).is_err())
    });
    dir.empty();
}
