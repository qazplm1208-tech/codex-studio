//! Git 只读访问、归档文件边界和独占写入。
use crate::{REVISION, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use zip::ZipArchive;

fn plain(path: &Path, want_dir: bool) -> Result<()> {
    let meta = fs::symlink_metadata(path).map_err(|_| "未找到所需的本机源码或目录")?;
    if meta.file_attributes() & 0x400 != 0
        || (want_dir && !meta.is_dir())
        || (!want_dir && !meta.is_file())
    {
        return Err("源码或工作目录不能是链接或重解析点".into());
    }
    Ok(())
}

pub fn directory(path: &Path) -> Result<PathBuf> {
    plain(path, true)?;
    let resolved = fs::canonicalize(path).map_err(|_| "无法解析绝对目录")?;
    let raw = resolved.to_str().ok_or("路径不是有效的 Unicode 文字")?;
    // Windows Git 使用普通盘符路径，长路径支持通过 core.longpaths 单独启用。
    if let Some(local) = raw.strip_prefix(r"\\?\")
        && local.as_bytes().get(1) == Some(&b':')
    {
        return Ok(PathBuf::from(local));
    }
    Ok(resolved)
}

pub fn checked_child(parent: &Path, name: &str) -> Result<PathBuf> {
    component(name)?;
    let path = directory(&parent.join(name))?;
    if path.parent() != Some(directory(parent)?.as_path()) {
        return Err("子目录超出指定源码目录".into());
    }
    Ok(path)
}

pub fn regular(path: &Path) -> Result<()> {
    plain(path, false)
}

pub(crate) fn component(part: &str) -> Result<()> {
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if part.is_empty()
        || part.ends_with([' ', '.'])
        || part.eq_ignore_ascii_case(".git")
        || part
            .chars()
            .any(|c| c.is_control() || ":\\/*?<>\"|".contains(c))
        || matches!(stem.as_str(), "nul" | "con" | "aux" | "prn")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.as_bytes()[3].is_ascii_digit())
    {
        return Err("源码或补丁路径含有无效的 Windows 文件名".into());
    }
    Ok(())
}

pub fn source_name(name: &str) -> Result<()> {
    if !name.starts_with("codex-rs/") {
        return Err("补丁或归档路径超出 codex-rs 源码目录".into());
    }
    for part in name.split('/') {
        component(part)?
    }
    Ok(())
}

pub fn git(src: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>> {
    let operation = match args.first().copied() {
        Some("rev-parse") => "验证固定提交",
        Some("init") => "初始化隔离仓库",
        Some("archive") => "导出固定 Rust 源码",
        Some("cat-file") => "读取本机对象",
        Some("apply") => "应用本地补丁",
        _ => return Err("未识别的 Git 操作".into()),
    };
    let mut cmd = Command::new("git.exe");
    cmd.current_dir(src)
        .creation_flags(0x08000000)
        .args(["-c", "core.autocrlf=false", "-c", "core.longpaths=true"])
        .args(args)
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_PREFIX",
    ] {
        cmd.env_remove(name);
    }
    let mut child = cmd
        .spawn()
        .map_err(|_| "无法启动本机 Git，请检查安装目录")?;
    let output = std::thread::scope(|scope| -> Result<std::process::Output> {
        let writer = if let Some(data) = input {
            let mut pipe = child.stdin.take().ok_or("无法打开 Git 输入管道")?;
            Some(scope.spawn(move || pipe.write_all(data)))
        } else {
            None
        };
        let out = child
            .wait_with_output()
            .map_err(|_| "获取 Git 检查结果失败")?;
        if !out.status.success() {
            return Err(format!(
                "Git {operation}失败，退出码 {}。请检查本机对象和补丁基线。",
                out.status.code().unwrap_or(-1)
            ));
        }
        if let Some(writer) = writer {
            writer
                .join()
                .map_err(|_| "写入 Git 输入流中断")?
                .map_err(|_| "未能传入完整的 Git 输入")?;
        }
        Ok(out)
    })?;
    Ok(output.stdout)
}

// 用一个只读子进程批量提取所需对象，避免一次补丁验证反复启动数十个 Git。
pub fn objects(src: &Path, names: &[&str]) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut request = String::new();
    for &name in names {
        if !matches!(name, "LICENSE" | "NOTICE") {
            source_name(name)?
        }
        request.push_str(REVISION);
        request.push(':');
        request.push_str(name);
        request.push('\n');
    }
    let bytes = git(src, &["cat-file", "--batch"], Some(request.as_bytes()))?;
    let mut pending = &bytes[..];
    let mut result = BTreeMap::new();
    for &name in names {
        let end = pending
            .iter()
            .position(|&b| b == b'\n')
            .ok_or("读取 Git 对象头失败")?;
        let fields = std::str::from_utf8(&pending[..end])
            .map_err(|_| "Git 对象头编码无效")?
            .split_ascii_whitespace()
            .collect::<Vec<_>>();
        if fields.len() != 3 || fields[1] != "blob" || fields[0].len() != 40 {
            return Err(format!("缺少固定提交中的本机文件：{name}"));
        }
        let size: usize = fields[2].parse().map_err(|_| "Git 对象长度无效")?;
        pending = &pending[end + 1..];
        if pending.get(size) != Some(&b'\n') {
            return Err("Git 对象数据长度不足".into());
        }
        result.insert(name.to_string(), pending[..size].to_owned());
        pending = &pending[size + 1..];
    }
    if !pending.is_empty() {
        return Err("Git 对象数量不符".into());
    }
    Ok(result)
}

pub fn digest(path: &Path) -> Result<String> {
    regular(path)?;
    let mut f = File::open(path).map_err(|_| "读取待核验源码失败")?;
    let mut hasher = Sha256::new();
    io::copy(&mut f, &mut hasher).map_err(|_| "计算源码摘要失败")?;
    Ok(hex::encode(hasher.finalize()))
}

fn fresh(path: &Path) -> Result<File> {
    let parent = path.parent().ok_or("写入目标路径无效")?;
    fs::create_dir_all(parent).map_err(|_| "无法创建源码子目录")?;
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|_| "无法新建源码文件，请检查同名文件与可用空间".into())
}

pub fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    fresh(path)?
        .write_all(bytes)
        .map_err(|_| "写入固定源码文件失败".into())
}

pub fn extract(bundle: &Path, dest: &Path) -> Result<usize> {
    regular(bundle)?;
    let file = File::open(bundle).map_err(|_| "无法读取源码归档")?;
    let mut zip = ZipArchive::new(file).map_err(|_| "Git 返回的 ZIP 结构不完整")?;
    if zip.is_empty() || zip.len() > 150_000 {
        return Err("源码归档文件数异常".into());
    }
    let mut total = 0u64;
    let mut count = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|_| "无法打开源码归档中的文件")?;
        let raw = entry.name().map_err(|_| "无法读取源码归档文件名")?;
        if entry.is_dir() && raw == "codex-rs/" {
            continue;
        }
        let name = raw.strip_suffix('/').unwrap_or(&raw).to_owned();
        source_name(&name)?;
        if entry.is_dir() {
            continue;
        }
        let n = entry.size();
        total = total.checked_add(n).ok_or("源码归档展开长度无效")?;
        if total > 4 * 1024 * 1024 * 1024 {
            return Err("源码归档展开长度超过上限".into());
        }
        // 与旧工具一致：Git 的源码链接作为普通文本文件写入，绝不跟随归档中的链接。
        let output = dest.join(name);
        let mut target = fresh(&output)?;
        let size = io::copy(&mut entry, &mut target).map_err(|_| "源码展开或完整性检查失败")?;
        if n != size {
            return Err("源码文件展开后长度不一致".into());
        }
        count += 1;
    }
    regular(&dest.join("codex-rs/Cargo.toml"))?;
    Ok(count)
}

fn files(src: &Path, dest: &Path, verify: bool) -> Result<()> {
    for entry in fs::read_dir(src).map_err(|_| "无法读取 Studio 模块目录")? {
        let entry = entry.map_err(|_| "无法读取模块清单")?;
        let file = entry.path();
        let name = entry.file_name();
        let name = name.to_str().ok_or("模块文件名无效")?;
        component(name)?;
        let target = dest.join(name);
        if entry
            .file_type()
            .map_err(|_| "无法读取模块文件类型")?
            .is_dir()
        {
            let dir = checked_child(src, name)?;
            if verify {
                checked_child(dest, name)?;
            } else {
                fs::create_dir(&target).map_err(|_| "无法新建 Studio 模块子目录")?;
            }
            files(&dir, &target, verify)?;
        } else {
            regular(&file)?;
            if !verify {
                let mut input = File::open(&file).map_err(|_| "无法读取本机模块文件")?;
                io::copy(&mut input, &mut fresh(&target)?).map_err(|_| "无法复制本机模块文件")?;
            }
            if digest(&file)? != digest(&target)? {
                return Err(format!("本机模块内容不一致：{name}"));
            }
        }
    }
    Ok(())
}

pub fn copy_module(root: &Path, target: &Path, name: &str, verify: bool) -> Result<()> {
    let src = checked_child(&checked_child(root, "crates")?, name)?;
    let dest = target.join(name);
    if verify {
        checked_child(target, name)?;
    } else {
        fs::create_dir(&dest).map_err(|_| "创建本机模块目录失败")?;
    }
    files(&src, &dest, verify)?;
    regular(&dest.join("Cargo.toml"))?;
    regular(&dest.join("Cargo.lock"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_relative_code() {
        for value in ["codex-rs/core/src/lib.rs", "codex-rs/.cargo/config.toml"] {
            source_name(value).unwrap();
        }
        for invalid in [
            "../codex-rs/a",
            "codex-rs/../x",
            "codex-rs/a\\b",
            "codex-rs/x:y",
            "codex-rs/.git/config",
            "codex-rs/con.txt",
            "codex-rs/name.",
        ] {
            assert!(source_name(invalid).is_err());
        }
    }
}
