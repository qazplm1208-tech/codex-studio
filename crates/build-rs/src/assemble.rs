//! 从本次清单、宿主摘要生成原生 Rust 引导器，正式输出只接受经过独立数据流校验和完整解压比对的新文件。
use super::{
    Options, Package,
    compile::build_command,
    output::{Result, check, copy_verified, digest, folder, mark, regular},
};
use std::{fs, path::Path, process::Command};

fn unoccupied(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(format!(
            "构建位置已存在或不可访问，请使用全新目录：{}",
            path.display()
        )),
    }
}

pub fn preflight(p: &Package) -> Result<()> {
    folder(&p.engine, false)?;
    regular(&p.sevenzip)?;
    unoccupied(&p.stage)?;
    unoccupied(&p.output)?;
    Ok(())
}

fn checked_seal(stage: &Path) -> Result<String> {
    let mark_file = stage.join("payload.sha256");
    regular(&mark_file)?;
    let declared = fs::read_to_string(&mark_file).map_err(|_| "无法读取清单摘要。")?;
    let actual = digest(&stage.join("payload.json"))?;
    check(
        actual == declared.trim(),
        "载荷清单摘要不一致，不能编译安装助手。",
    )?;
    Ok(actual)
}

fn bootstrap_command(c: &Options, version: &str, seal: &str, host: &str) -> Result<Command> {
    let mut command = build_command(c, "crates/bootstrap-rs", false, version, Some(seal))?;
    command.env("STUDIO_HOST_SHA256", host);
    Ok(command)
}

pub fn package(c: &Options, p: &Package, version: &str) -> Result<()> {
    let tool = c.binaries.join("StudioPackage.exe");
    let name = format!("Codex-Studio-Setup-{version}-x64.exe");
    let final_path = p.output.join(&name);
    let scratch = p
        .output
        .join(format!(".studio-pack-{}", std::process::id()));
    let installer = scratch.join(&name);
    if !c.dry {
        regular(&tool)?;
        regular(&c.root.join("crates/bootstrap-rs/Cargo.toml"))?;
        regular(&c.root.join("crates/bootstrap-rs/Cargo.lock"))?;
        unoccupied(&p.stage)?;
        unoccupied(&p.output)?;
        folder(&p.output, true)?;
        fs::create_dir(&scratch).map_err(|_| "无法创建独立打包目录。")?;
        folder(&scratch, false)?;
    }
    let mut prepare = Command::new(&tool);
    prepare
        .arg("prepare")
        .arg("--root")
        .arg(&c.root)
        .arg("--engine")
        .arg(&p.engine)
        .arg("--binaries")
        .arg(&c.binaries)
        .arg("--output")
        .arg(&p.stage);
    c.run("按固定清单生成发布材料。", &mut prepare)?;
    let seal = if c.dry {
        "<运行时读取并核对 64 位清单摘要>".to_owned()
    } else {
        checked_seal(&p.stage)?
    };
    println!("绑定 STUDIO_PAYLOAD_SHA256={seal}");
    let mut compiler = build_command(c, "crates/setup-rs", false, version, Some(&seal))?;
    c.run("第二轮编译带清单摘要的安装与回退助手。", &mut compiler)?;
    let helper = c.runtime_target.join("release/StudioSetup.exe");
    let dest = p.stage.join("SetupHost.exe");
    if c.dry {
        println!("  独立复制 {} → {}", helper.display(), dest.display());
    } else {
        unoccupied(&dest)?;
        copy_verified(&helper, &dest)?;
        check(
            checked_seal(&p.stage)? == seal,
            "准备安装组件时载荷清单有变化。",
        )?;
    }
    let host = if c.dry {
        "<按本次 SetupHost.exe 实际字节计算>".to_owned()
    } else {
        digest(&dest)?
    };
    println!("绑定 STUDIO_HOST_SHA256={host}");
    let mut bootstrap = bootstrap_command(c, version, &seal, &host)?;
    c.run("编译带版本、清单和宿主摘要的 Rust 引导器。", &mut bootstrap)?;
    let filename = "StudioInstaller.exe";
    let raw = c.runtime_target.join("release").join(filename);
    let stub = p.stage.join(filename);
    if c.dry {
        println!("  独立复制 {} → {}", raw.display(), stub.display());
    } else {
        unoccupied(&stub)?;
        copy_verified(&raw, &stub)?;
        copy_verified(&raw, &c.binaries.join(filename))?;
        check(
            checked_seal(&p.stage)? == seal && digest(&dest)? == host,
            "构建引导器期间宿主或载荷已变化。",
        )?;
    }
    let mut builder = Command::new(&tool);
    builder
        .arg("bundle")
        .arg("--root")
        .arg(&c.root)
        .arg("--stage")
        .arg(&p.stage)
        .arg("--installer")
        .arg(&installer);
    let produce = (|| -> Result<()> {
        c.run(
            "生成独立 Zstandard ZIP 并追加到本次 Rust 引导器。",
            &mut builder,
        )?;
        let mut verify = Command::new(&tool);
        verify
            .arg("verify")
            .arg("--root")
            .arg(&c.root)
            .arg("--stage")
            .arg(&p.stage)
            .arg("--installer")
            .arg(&installer)
            .arg("--sevenzip")
            .arg(&p.sevenzip);
        let before = if c.dry {
            String::new()
        } else {
            digest(&installer)?
        };
        c.run(
            "独立验证安装包摘要、文件白名单、数据流和解压结果。",
            &mut verify,
        )?;
        if c.dry {
            println!(
                "  只有全部核验通过后，才生成 {} 和 SHA256SUMS.txt。",
                final_path.display()
            );
            return Ok(());
        }
        check(
            checked_seal(&p.stage)? == seal
                && digest(&dest)? == host
                && before == digest(&installer)?,
            "验证期间产物发生变化，不能发布。",
        )?;
        unoccupied(&final_path)?;
        fs::rename(&installer, &final_path).map_err(|_| "无法将验证成功的安装包放入输出目录。")?;
        check(digest(&final_path)? == before, "最终输出摘要不一致。")?;
        let checksum = format!("{before}  {name}\r\n");
        let sum_file = p.output.join("SHA256SUMS.txt");
        mark(&sum_file, checksum.as_bytes())?;
        let result = fs::read(&sum_file).map_err(|_| "读取校验记录失败。")?;
        check(result == checksum.as_bytes(), "校验记录回读失败。")?;
        println!("安装包：{}\nSHA-256：{before}", final_path.display());
        Ok(())
    })();
    if !c.dry {
        if produce.is_err() && regular(&installer).is_ok() {
            // 保留核验失败的封包，改为非可执行后缀。不会把它列为正式产物。
            let _ = fs::rename(&installer, scratch.join("unverified.invalid"));
        }
        let _ = fs::remove_dir(&scratch);
    }
    produce
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::{OsStr, OsString};

    #[test]
    fn bootstrap_needs_both_digests() {
        let c = Options::parse(
            ["build", "--root", r"C:\打包 目录", "--dry-run"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        let seal = "f".repeat(64);
        let host = "7".repeat(64);
        let cmd = bootstrap_command(&c, "0.177.4-c10", &seal, &host).unwrap();
        for (key, value) in [
            ("STUDIO_BUILD_VERSION", "0.177.4-c10"),
            ("STUDIO_PAYLOAD_SHA256", seal.as_str()),
            ("STUDIO_HOST_SHA256", host.as_str()),
        ] {
            assert!(
                cmd.get_envs()
                    .any(|(k, v)| k == OsStr::new(key) && v == Some(OsStr::new(value)))
            );
        }
        assert!(
            cmd.get_args()
                .any(|p| Path::new(p) == c.root.join("crates/bootstrap-rs/Cargo.toml"))
        );
    }
}
