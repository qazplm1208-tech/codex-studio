//! 构建目录是显式路径。写入前复核所有上级目录，拒绝覆盖任意链接或未通过摘要确认的文件。
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

pub type Result<T> = std::result::Result<T, String>;

pub fn check(ok: bool, message: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(message.to_owned()) }
}

pub fn folder(path: &Path, create: bool) -> Result<()> {
    check(path.is_absolute(), "构建位置必须使用绝对路径。")?;
    for dir in path.ancestors() {
        match fs::symlink_metadata(dir) {
            Ok(m) => check(
                m.is_dir() && m.file_attributes() & 0x400 == 0,
                "构建位置不能是链接或普通文件。",
            )?,
            Err(e) if create && e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return Err(format!("无法读取构建目录 {}。", dir.display())),
        }
    }
    if create {
        fs::create_dir_all(path).map_err(|_| "无法创建工作目录。")?;
        folder(path, false)?;
    }
    Ok(())
}

pub fn regular(path: &Path) -> Result<()> {
    folder(path.parent().ok_or("文件路径不完整。")?, false)?;
    let m =
        fs::symlink_metadata(path).map_err(|_| format!("找不到构建文件 {}。", path.display()))?;
    check(
        m.is_file() && m.file_attributes() & 0x400 == 0,
        "构建文件必须是普通文件。",
    )
}

pub fn digest(path: &Path) -> Result<String> {
    regular(path)?;
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(0x200000)
        .open(path)
        .map_err(|_| "无法打开待校验文件。")?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buffer).map_err(|_| "读回校验失败。")?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub fn mark(path: &Path, data: &[u8]) -> Result<()> {
    let mut f = File::create_new(path).map_err(|_| "校验记录无法新建。")?;
    f.write_all(data)
        .and_then(|_| f.sync_all())
        .map_err(|_| "无法保存校验记录。".into())
}

pub fn copy_verified(from: &Path, to: &Path) -> Result<()> {
    let dir = to.parent().ok_or("输出路径异常。")?;
    folder(dir, false)?;
    let name = to
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("输出文件名无效。")?;
    let expected = digest(from)?;
    if to.try_exists().map_err(|_| "目标路径不可访问。")? {
        if digest(to)? == expected {
            return Ok(());
        }
    }
    let tmp = dir.join(format!(".{name}.{}.new", std::process::id()));
    let mut input = File::open(from).map_err(|_| "无法打开编译产物。")?;
    let mut out = File::create_new(&tmp).map_err(|_| "无法创建二进制暂存文件。")?;
    let result = io::copy(&mut input, &mut out).and_then(|_| out.sync_all());
    drop(out);
    let saved = (|| {
        result.map_err(|_| "无法写入二进制文件。")?;
        check(digest(&tmp)? == expected, "复制编译产物时数据不一致。")?;
        if to.try_exists().map_err(|_| "输出文件状态异常。")? {
            regular(to)?;
        }
        fs::rename(&tmp, to).map_err(|_| "写入平铺目录失败，请检查文件占用。")?;
        check(digest(to)? == expected, "写回后的可执行文件摘要不一致。")
    })();
    if saved.is_err() && regular(&tmp).is_ok() {
        let _ = fs::remove_file(tmp);
    }
    saved
}
