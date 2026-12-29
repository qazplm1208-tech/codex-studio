#![recursion_limit = "512"]
//! Studio 共用的只读目录识别、原子写入与 Windows 进程边界。
pub use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::os::windows::{ffi::OsStrExt, fs::MetadataExt, process::CommandExt};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub type Res<T> = Result<T, String>;
pub const CREATE_NO_WINDOW: u32 = 0x08000000;
pub const SEPARATE: u32 = 0x00000200 | 0x08000000;
pub const PRODUCT: &str = "CodexStudio.Windows.x64.01774";
pub fn now() -> i64 {
    chrono::Local::now().timestamp_millis()
}
pub fn digest(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes.as_ref()))
}
pub fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
pub fn key(group: &str, value: &str) -> String {
    uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_OID,
        format!("studio1/{group}/{value}").as_bytes(),
    )
    .simple()
    .to_string()
}
pub fn hex_id(v: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&v.len())
        && v.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
pub fn millis(v: &V) -> i64 {
    v.as_i64().unwrap_or_default()
}
pub fn string(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn flag(v: &V) -> bool {
    v == true
}
pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}
pub fn normalized(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_lowercase()
}
pub fn plain(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|s| s.is_file() && s.file_attributes() & 1024 == 0)
}
pub fn ordinary(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|s| s.is_dir() && s.file_attributes() & 1024 == 0)
}
pub fn guard(dir: &Path) -> Res<()> {
    if !dir.is_absolute() {
        return Err("只允许本机绝对目录。".into());
    }
    for p in dir.ancestors() {
        match fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() && m.file_attributes() & 1024 == 0 => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err("目录不存在、不可读或包含重解析点。".into()),
        }
    }
    Ok(())
}
pub fn mkdir(dir: &Path) -> Res<()> {
    guard(dir)?;
    if !dir.is_dir() {
        fs::create_dir_all(dir).map_err(|_| "创建本机目录失败。")?;
    }
    guard(dir)
}
pub fn small(p: impl AsRef<Path>, limit: u64) -> Res<Vec<u8>> {
    let p = p.as_ref();
    if !plain(p) {
        return Err("本机文件缺失或为链接。".into());
    }
    let input = File::open(p).map_err(|_| "无法打开本机文件。")?;
    let size = input.metadata().map_err(|_| "无法检查本机文件。")?.len();
    if size > limit {
        return Err("本机文件超出允许大小。".into());
    }
    let mut raw = Vec::with_capacity(size as usize);
    input
        .take(limit + 1)
        .read_to_end(&mut raw)
        .map_err(|_| "读取本机文件失败。")?;
    if raw.len() as u64 > limit {
        return Err("读取内容过长。".into());
    }
    Ok(raw)
}
pub fn parse_json(raw: &[u8]) -> Res<V> {
    serde_json::from_slice(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw))
        .map_err(|_| "本机 JSON 格式异常。".into())
}
pub fn read_json(p: impl AsRef<Path>, limit: u64) -> Res<V> {
    parse_json(&small(p, limit)?)
}
pub fn save(p: impl AsRef<Path>, v: &V) -> Res<()> {
    atomic(
        p.as_ref(),
        &serde_json::to_vec(v).map_err(|_| "写入数据编码失败。")?,
        None,
    )
}
pub fn atomic(path: &Path, bytes: &[u8], expected: Option<&[u8]>) -> Res<()> {
    let dir = path.parent().ok_or("无效的本机文件名。")?;
    mkdir(dir)?;
    if path.exists() && !plain(path) {
        return Err("拒绝覆盖非常规文件。".into());
    }
    let tmp = dir.join(format!(".studio-write-{}.tmp", id()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|_| "创建本机临时文件失败。")?;
    let op = || -> Res<()> {
        f.write_all(bytes)
            .and_then(|_| f.sync_all())
            .map_err(|_| "本机临时文件写入失败。")?;
        drop(f);
        if let Some(old) = expected
            && small(path, 32768)? != old
        {
            return Err("其他窗口已更新设置，请刷新后再保存。".into());
        }
        fs::rename(&tmp, path).map_err(|_| "原子替换本机文件失败。".into())
    };
    let answer = op();
    if answer.is_err() {
        let _ = fs::remove_file(tmp);
    }
    answer
}
pub fn sha(path: &Path) -> Res<String> {
    if !plain(path) {
        return Err("待校验文件不存在或为链接。".into());
    }
    let mut file = File::open(path).map_err(|_| "文件校验读取失败。")?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 512 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|_| "读取校验数据失败。")?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex::encode(hash.finalize()))
}
pub fn verify(path: &Path, want: &str) -> Res<()> {
    if !hex_id(want, 64, 64) || sha(path)? != want {
        return Err(format!(
            "{} 完整性校验未通过。",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct App {
    pub root: PathBuf,
    pub store: PathBuf,
    pub local: PathBuf,
    pub home: PathBuf,
    pub sqlite: PathBuf,
}
impl App {
    pub fn discover() -> Res<Self> {
        let file = env::current_exe().map_err(|_| "无法定位应用程序。")?;
        let dir = file.parent().ok_or("缺少安装根目录。")?;
        let root = if dir
            .file_name()
            .is_some_and(|x| x.eq_ignore_ascii_case("desktop"))
        {
            dir.parent()
        } else if dir.ends_with("desktop/resources/app") {
            dir.ancestors().nth(3)
        } else {
            None
        }
        .ok_or("请在 Studio 安装目录内运行。")?;
        Self::at(root.to_owned())
    }
    pub fn at(root: PathBuf) -> Res<Self> {
        let local = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or("没有本机应用数据目录。")?;
        let home = env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join(".codex")))
            .ok_or("缺少用户会话目录。")?;
        let sqlite = env::var_os("CODEX_SQLITE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.clone());
        if [&root, &local, &home, &sqlite]
            .iter()
            .any(|p| !p.is_absolute())
        {
            return Err("本机目录未使用绝对路径。".into());
        }
        let store = local.join("CodexPinned-0.177.4");
        Ok(Self {
            root,
            local,
            home,
            store,
            sqlite,
        })
    }
    pub fn app(&self) -> PathBuf {
        self.root.join("desktop/resources/app")
    }
    pub fn live(&self) -> PathBuf {
        self.store.join("live-compact")
    }
    pub fn prefs(&self) -> PathBuf {
        self.root.join("live-compact.json")
    }
    pub fn service(&self, custom: bool) -> PathBuf {
        self.root.join(if custom {
            "engine/bin/codex-studio-app-server.exe"
        } else {
            "engine/bin/codex-studio-native.exe"
        })
    }
    pub fn validated_service(&self, custom: bool) -> Res<PathBuf> {
        let want = small(
            self.app().join(if custom {
                "compact/server.sha256"
            } else {
                "compact/native.sha256"
            }),
            128,
        )?;
        let path = self.service(custom);
        verify(&path, String::from_utf8_lossy(&want).trim())?;
        Ok(path)
    }
    pub fn config(&self) -> Res<V> {
        settings::values(self)
    }
    pub fn meta(&self) -> V {
        read_json(
            self.root.join(".codex-studio-install.json"),
            10 * 1024 * 1024,
        )
        .ok()
        .filter(|x| {
            x["product"] == PRODUCT
                && normalized(Path::new(string(&x["root"]))) == normalized(&self.root)
                && x["portable"].is_boolean()
                && crate::history::valid_build(string(&x["version"]))
                && string(&x["version"]).contains("-c")
        })
        .unwrap_or(V::Null)
    }
}
pub fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.creation_flags(CREATE_NO_WINDOW);
    for k in [
        "NODE_OPTIONS",
        "NODE_PATH",
        "ELECTRON_RUN_AS_NODE",
        "STUDIO_CANDIDATE",
        "CODEX_STUDIO_CHECKPOINT_IMPORT",
        "CODEX_APP_SERVER_WS_URL",
        "CODEX_APP_TOOLS_PIPE_PATH",
        "CODEX_THREAD_ID",
        "CODEX_SESSION_ID",
        "CODEX_TURN_ID",
        "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
        "CODEX_ELECTRON_RESOURCES_PATH",
        "CODEX_ELECTRON_BUNDLED_PLUGINS_RESOURCES_PATH",
        "CODEX_TPP_LOCAL_EXECUTOR_CLI_PATH",
        "CODEX_MANAGED_BY_NPM",
        "CODEX_SANDBOX",
        "CODEX_SANDBOX_NETWORK_DISABLED",
        "CODEX_STUDIO_DESKTOP",
        "CODEX_STUDIO_LC_HOME",
        "CODEX_STUDIO_LIVE_COMPACT",
    ] {
        cmd.env_remove(k);
    }
    cmd
}
pub fn detached(cmd: &mut Command) -> Res<()> {
    start_child(cmd).map(drop)
}
pub fn start_child(cmd: &mut Command) -> Res<std::process::Child> {
    cmd.creation_flags(SEPARATE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "本机程序未能启动。".into())
}
pub fn output(
    cmd: &mut Command,
    timeout: Duration,
    limit: usize,
    input: Option<Vec<u8>>,
) -> Res<(bool, Vec<u8>)> {
    cmd.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    let mut task = cmd.spawn().map_err(|_| "启动本机组件失败。")?;
    let start = Instant::now();
    let out = task.stdout.take().ok_or("无法读取本机组件的应答。")?;
    let reader = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = out.take(limit as u64 + 1).read_to_end(&mut b);
        b
    });
    if let Some(bytes) = input
        && let Some(mut tx) = task.stdin.take()
    {
        let _ = tx.write_all(&bytes);
    }
    loop {
        if let Some(status) = task.try_wait().map_err(|_| "检查子进程状态失败。")? {
            let raw = reader.join().map_err(|_| "读取子进程输出失败。")?;
            if raw.len() > limit {
                return Err("本地应答超出安全上限。".into());
            }
            return Ok((status.success(), raw));
        }
        if start.elapsed() > timeout {
            let _ = task.kill();
            let _ = task.wait();
            return Err("等待本机组件超时。".into());
        }
        std::thread::sleep(Duration::from_millis(12));
    }
}
#[cfg(feature = "storage")]
mod appearance;
pub mod background;
#[cfg(feature = "storage")]
mod feedback;
/// 仅供本机窗口显示绑定请求和可选的用户窗口，不执行任何交互。
pub fn background_status(ctx: &App, choose: &V) -> Res<V> {
    background::authorization::status(ctx, choose)
}
pub mod settings;

pub fn file_lock(path: &Path) -> Res<File> {
    use std::os::windows::fs::OpenOptionsExt;
    if path.exists() && !plain(path) {
        return Err("锁文件不安全。".into());
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(
            windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE
                | windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT,
        )
        .open(path)
        .map_err(|_| "另一个窗口正在操作，请稍后重试。".into())
}
pub mod history;
pub mod iab;
pub mod jobs;
pub mod mcp;
pub mod memory;
pub mod metrics;
pub mod monitor;
pub mod official;
pub mod operations;
pub mod page;
pub mod performance;
pub mod revisions;
#[cfg(feature = "storage")]
#[allow(dead_code)]
mod review_gate;
pub mod routes;
pub mod sidebar;
pub mod update_bridge;
#[path = "../../windows-update.rs"]
mod update_sync;
pub mod usage;
