//! 当前仓库的 Windows 独立发行打包器。只复制明确清单，不递归收集工作目录或个人资料。
mod bundle;
mod prepare;
mod privacy;
mod verify;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;

const ENGINE: &str = "0.177.4";
const APP: &str = "desktop/resources/app";
const BINARIES: [&str; 7] = [
    "StudioRuntime.exe",
    "StudioArchive.exe",
    "StudioDesktop.exe",
    "StudioVoice.exe",
    "OfficialDesktop.exe",
    "studio-dictation-stream.exe",
    "studio-transcribe.exe",
];
const SERVICES: [(&str, &str); 2] = [
    ("codex-studio-native.exe", "native"),
    ("codex-studio-app-server.exe", "server"),
];
const LAUNCHER: &str = "desktop/Codex Studio.exe";
const DOCS: [&str; 5] = [
    "README.md",
    "THIRD_PARTY.md",
    "docs/build.md",
    "docs/install.md",
    "docs/usage.md",
];
const CONFIG: &str = "live-compact.json";
const NOTICE: [(&str, &str); 3] = [
    ("third_party/codex/LICENSE", "licenses/codex/LICENSE"),
    ("third_party/codex/NOTICE", "licenses/codex/NOTICE"),
    ("third_party/rust/NOTICE.txt", "licenses/rust/NOTICE.txt"),
];
const UI_FILES: [&str; 8] = [
    "package.json",
    "pin.json",
    "studio/registry/.agents/plugins/marketplace.json",
    "studio/registry/plugins/codex-studio/.codex-plugin/plugin.json",
    "studio/registry/plugins/codex-studio/assets/studio.svg",
    "compact/upstream/LICENSE",
    "compact/upstream/LICENSE-PENRO",
    "compact/upstream/NOTICE",
];
const FIXED: &[u8] = include_bytes!("../../../desktop/resources/app/pin.json");
const REPARSE: u32 = 0x400;
const OPEN_REPARSE: u32 = 0x200000;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Mapping {
    p: String,
    sha: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct Manifest {
    version: String,
    files: BTreeMap<String, String>,
    pins: BTreeMap<String, Mapping>,
}

fn check(ok: bool, message: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(message.to_owned()) }
}

fn valid_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
}

fn version_ok(v: &str) -> bool {
    let Some(tail) = v.strip_prefix("0.177.4-c") else {
        return false;
    };
    tail.parse::<u16>()
        .is_ok_and(|n| n > 0 && n.to_string() == tail)
}

fn allowed(name: &str) -> bool {
    let invalid = ['\\', ':', '\0', '*', '?', '"', '<', '>', '|'];
    if name.is_empty() || name.starts_with('/') || name.contains(invalid) {
        return false;
    }
    let s = name.to_lowercase();
    if s.starts_with("app/") || s.starts_with("previous/") {
        return false;
    }
    for item in s.split('/') {
        if item.is_empty()
            || item.ends_with(['.', ' '])
            || item.bytes().any(|v| v < 32)
            || matches!(
                item,
                ".git"
                    | ".env"
                    | ".codex"
                    | "auth.json"
                    | "credentials.json"
                    | "app.asar.unpacked"
                    | "skydive"
                    | "chatgpt.exe"
                    | "skydive.exe"
                    | "archive.key"
                    | "sessions"
                    | "usage-v1"
                    | ".mcp.json"
                    | "config.toml"
            )
        {
            return false;
        }
    }
    ![
        ".js",
        ".cjs",
        ".mjs",
        ".ps1",
        ".cmd",
        ".bat",
        ".cs",
        ".py",
        ".asar",
        ".log",
        ".sqlite",
        ".sqlite3",
        ".pfx",
        ".pem",
        ".key",
        ".jsonl",
        ".lnk",
        ".dmp",
        ".bak",
        ".pdb",
        ".tmp",
        ".zip",
        ".7z",
        ".msix",
        ".msixbundle",
        ".appx",
        ".appxbundle",
        ".p7x",
    ]
    .iter()
    .any(|ext| s.ends_with(ext))
}

fn folder(dir: &Path) -> Result<()> {
    check(dir.is_absolute(), "目录路径不是绝对路径。")?;
    for p in dir.ancestors() {
        let m = fs::symlink_metadata(p).map_err(|_| "无法读取打包目录。")?;
        check(
            m.is_dir() && m.file_attributes() & REPARSE == 0,
            "打包目录含有重解析点或非目录项目。",
        )?;
    }
    Ok(())
}

// 新建暂存树前先核对所有已有祖先，避免在链接指向的位置创建子目录。
fn ensure_folder(path: &Path) -> Result<()> {
    check(path.is_absolute(), "目录不是绝对路径。")?;
    for dir in path.ancestors() {
        match fs::symlink_metadata(dir) {
            Ok(m) => check(
                m.is_dir() && m.file_attributes() & REPARSE == 0,
                "打包位置包含链接或普通文件。",
            )?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("无法读取打包目录。".into()),
        }
    }
    fs::create_dir_all(path).map_err(|_| "不能创建打包目录。")?;
    folder(path)
}

fn plain(path: &Path) -> Result<File> {
    folder(path.parent().ok_or("缺少有效的父目录。")?)?;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(OPEN_REPARSE)
        .open(path)
        .map_err(|_| {
            format!(
                "无法读取必要文件 {}。",
                path.file_name().unwrap_or_default().to_string_lossy()
            )
        })?;
    let m = file.metadata().map_err(|_| "无法核验文件类型。")?;
    check(
        m.is_file() && m.file_attributes() & REPARSE == 0,
        "安装文件必须是普通文件。",
    )?;
    Ok(file)
}

fn bytes(path: &Path) -> Result<Vec<u8>> {
    let file = plain(path)?;
    let mut data = Vec::new();
    file.take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "文件读取失败。")?;
    check(
        data.len() <= 8 * 1024 * 1024,
        "非二进制文件超出 8 MiB 上限。",
    )?;
    Ok(data)
}

fn json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let b = bytes(path)?;
    serde_json::from_slice(b.strip_prefix(&[239, 187, 191]).unwrap_or(&b))
        .map_err(|_| "无法读取打包清单 JSON。".into())
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut b = serde_json::to_vec_pretty(value).map_err(|_| "无法生成清单。")?;
    b.push(b'\n');
    Ok(b)
}

fn digest(path: &Path) -> Result<String> {
    let mut src = plain(path)?;
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = src.read(&mut buf).map_err(|_| "无法核验文件摘要。")?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
    }
    Ok(format!("{:x}", sha.finalize()))
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut out = File::create_new(path).map_err(|_| "创建新文件失败，目标可能已存在。")?;
    out.write_all(bytes).map_err(|_| "写入文件失败。")?;
    out.sync_all().map_err(|_| "提交文件失败。")?;
    Ok(())
}

fn pe_x64(path: &Path) -> Result<()> {
    let mut input = plain(path)?;
    let mut header = [0u8; 64];
    input
        .read_exact(&mut header)
        .map_err(|_| "无法读取 Windows 文件头。")?;
    check(&header[..2] == b"MZ", "打包组件不是 PE 可执行文件。")?;
    let offset = u32::from_le_bytes(header[60..64].try_into().unwrap());
    check((64..=1024 * 1024).contains(&offset), "PE 头偏移无效。")?;
    let mut win = [0u8; 6];
    input
        .seek(SeekFrom::Start(offset as u64))
        .and_then(|_| input.read_exact(&mut win))
        .map_err(|_| "读取 PE 标记失败。")?;
    check(
        &win[..4] == b"PE\0\0" && win[4..] == [0x64, 0x86],
        "构建的本机组件不是 Windows x64 程序。",
    )
}

struct Plan {
    root: PathBuf,
    version: String,
    fixed: Manifest,
    required: BTreeSet<String>,
}

impl Plan {
    fn from(root: PathBuf) -> Result<Self> {
        folder(&root)?;
        let package: Value = json(&root.join(APP).join("package.json"))?;
        let plugin: Value = json(&root.join(APP).join(UI_FILES[3]))?;
        let version = package["version"]
            .as_str()
            .ok_or("缺少 Studio 版本号。")?
            .to_owned();
        check(
            version_ok(&version) && plugin["version"] == version,
            "安装版本与插件或引擎版本不一致。",
        )?;
        let pin: Manifest = json(&root.join(APP).join("pin.json"))?;
        let expected: Manifest =
            serde_json::from_slice(FIXED).map_err(|_| "打包器内部的引擎索引无效。")?;
        check(
            pin.version == ENGINE
                && pin.pins.len() == 6
                && pin.files.len() == 46
                && pin.files == expected.files
                && pin.pins == expected.pins,
            "固定引擎清单不符。",
        )?;
        let mut required = BTreeSet::new();
        for x in pin.files.keys() {
            required.insert(format!("engine/{x}"));
        }
        for (exe, short) in SERVICES {
            required.insert(format!("engine/bin/{exe}"));
            required.insert(format!("{APP}/compact/{short}.sha256"));
        }
        for item in UI_FILES
            .into_iter()
            .chain(BINARIES)
            .chain(["native-files.json"])
        {
            required.insert(format!("{APP}/{item}"));
        }
        required.extend(DOCS.iter().map(|s| s.to_string()));
        required.extend(NOTICE.map(|(_, name)| name.to_owned()));
        required.extend([CONFIG.to_owned(), LAUNCHER.to_owned()]);
        if root
            .join("LICENSE")
            .try_exists()
            .map_err(|_| "无法核对源码许可文件。")?
        {
            required.insert("LICENSE".into());
        }
        check(
            required.iter().all(|s| allowed(s)),
            "清单包含不应发布的文件。",
        )?;
        Ok(Self {
            root,
            version,
            fixed: pin,
            required,
        })
    }
}

type Input = BTreeMap<String, PathBuf>;

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let op = args
        .next()
        .and_then(|v| v.into_string().ok())
        .ok_or("需要 prepare、bundle 或 verify 子命令。")?;
    let expected = match op.as_str() {
        "prepare" => vec!["--root", "--engine", "--binaries", "--output"],
        "bundle" => vec!["--root", "--stage", "--installer"],
        "verify" => vec!["--root", "--stage", "--installer", "--sevenzip"],
        _ => return Err("无法识别的打包命令。".into()),
    };
    let mut values = Input::new();
    while let Some(key) = args.next() {
        let key = key.to_str().ok_or("无效参数。")?;
        check(expected.contains(&key), "无法识别的打包选项。")?;
        let raw = args
            .next()
            .filter(|s| !s.is_empty())
            .ok_or("打包参数不完整。")?;
        let path = std::path::absolute(raw).map_err(|_| "无法解析打包路径。")?;
        check(
            values.insert(key.to_owned(), path).is_none(),
            "打包参数重复。",
        )?;
    }
    check(values.len() == expected.len(), "请提供全部打包参数。")?;
    let plan = Plan::from(values["--root"].clone())?;
    match op.as_str() {
        "prepare" => prepare::run(&plan, &values),
        "bundle" => bundle::run(&plan, &values),
        _ => verify::run(&plan, &values),
    }
}
fn main() {
    if let Err(message) = run() {
        eprintln!("发行检查失败：{message}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_relative_entries() {
        let pinned: Manifest = serde_json::from_slice(FIXED).unwrap();
        assert_eq!(pinned.files.len(), 46);
        assert_eq!(pinned.pins.len(), 6);
        for f in pinned.files.keys() {
            assert!(allowed(&format!("engine/{f}")));
        }
        for file in [
            "../config.toml",
            "desktop/../app/trial",
            "desktop/auth.json",
            "desktop/resources/app/archive.key",
            "desktop/resources/app/studio/registry/.mcp.json",
            "engine/x/msix.msix",
            "app/ChatGPT.exe",
            "engine\\bin\\unknown.exe",
            "desktop/credentials.json",
            "desktop/session.sqlite",
            "desktop/unknown.cjs",
            "desktop/tmp.ps1",
            "desktop/file.py",
            "desktop/thing.js",
            "desktop/app.asar",
        ] {
            assert!(!allowed(file), "{file}");
        }
        assert!(allowed("desktop/Codex Studio.exe"));
        assert!(allowed("licenses/rust/NOTICE.txt"));
    }
    #[test]
    fn version_invariant() {
        for valid in ["0.177.4-c6", "0.177.4-c7", "0.177.4-c8", "0.177.4-c65535"] {
            assert!(version_ok(valid));
        }
        for bad in [
            "0.177.4-c0",
            "0.177.4-c65.5",
            "0.177.4-c65536",
            "0.177.4-c08",
            "0.178.0-c8",
        ] {
            assert!(!version_ok(bad));
        }
    }
}
