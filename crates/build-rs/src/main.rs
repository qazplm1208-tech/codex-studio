//! 使用现有 Windows x64 MSVC 开发环境调度 Rust 构建、引导器绑定、ZIP 封装和独立复核。
//! 生产路径不调用 PowerShell、Python、Node 或脚本解释器，不替换现有用户安装。
mod assemble;
mod compile;
mod output;

use output::{Result, check, folder, regular};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const USAGE: &str = r#"Codex Studio 的 Windows x64 构建工具。请先进入 x64 MSVC 开发环境。

StudioBuild.exe build --root <仓库> --jobs 2 --offline --runtime-target <原生目标目录> --binaries <输出二进制目录>
StudioBuild.exe package --root <仓库> --jobs 2 --offline --runtime-target <原生目标目录> --binaries <输出二进制目录> --engine <官方固定引擎目录> --stage <暂存目录> --output <新发行目录> --sevenzip <7z.exe>

可选项
  --dry-run           只显示构建计划。不会编译、启动程序、下载或写入文件。
  --engine-target     固定引擎编译输出位置，默认为仓库下 build\target。
  --skip-engines      不重新编译固定引擎和听写模块，复用引擎目标目录内的四个现有产物。
  --reuse-binaries    仅 package 可用，复用明确指定的平铺目录。仍会绑定安装助手和引导器。
  --cargo             指定 cargo.exe。默认沿用当前 cargo run 的工具链或 PATH 中的 Cargo。
  --jobs              并发数 1 至 32，默认 2。所有依赖均使用锁文件。
  --offline           禁止 Cargo 联网。准备源码和依赖需在本命令启动之前完成。"#;

pub struct Options {
    root: PathBuf,
    binaries: PathBuf,
    runtime_target: PathBuf,
    engine_target: PathBuf,
    cargo: OsString,
    jobs: usize,
    offline: bool,
    dry: bool,
    skip_engines: bool,
    reuse: bool,
    packaging: Option<Package>,
}

pub struct Package {
    engine: PathBuf,
    stage: PathBuf,
    output: PathBuf,
    sevenzip: PathBuf,
}

fn absolute(path: impl AsRef<Path>) -> Result<PathBuf> {
    let full = std::path::absolute(path).map_err(|_| "无法解析构建路径。")?;
    let text = full.to_str().ok_or("路径不是有效的 Unicode。")?;
    check(
        !text.contains(['\n', '\r', '"', '\0', '\u{1f}']),
        "路径包含不支持的控制字符。",
    )?;
    Ok(full)
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self> {
        let action = args.next().ok_or("缺少 build 或 package 命令。")?;
        let package = action == "package";
        check(
            package || action == "build",
            "构建子命令必须是 build 或 package。",
        )?;
        let mut flags = BTreeSet::new();
        let mut params = BTreeMap::new();
        while let Some(key) = args.next() {
            let flag = key.to_str().ok_or("参数名无效。")?;
            match flag {
                "--offline" | "--dry-run" | "--skip-engines" | "--reuse-binaries" => {
                    check(flags.insert(flag.to_owned()), "不能重复指定构建选项。")?;
                }
                "--root" | "--binaries" | "--runtime-target" | "--engine-target" | "--cargo"
                | "--jobs" | "--engine" | "--stage" | "--output" | "--sevenzip" => {
                    if !package
                        && matches!(flag, "--engine" | "--stage" | "--output" | "--sevenzip")
                    {
                        return Err(format!("选项 {flag} 仅可在 package 时使用。"));
                    }
                    let raw = args
                        .next()
                        .filter(|v| !v.is_empty() && !v.to_string_lossy().starts_with("--"))
                        .ok_or_else(|| format!("请给 {flag} 指定参数。"))?;
                    check(
                        params.insert(flag.to_owned(), raw).is_none(),
                        "构建参数重复。",
                    )?;
                }
                _ => return Err("未知选项，请运行 StudioBuild.exe --help。".into()),
            }
        }
        let root = absolute(
            params
                .get("--root")
                .map(OsString::as_os_str)
                .unwrap_or(OsStr::new(".")),
        )?;
        let path = |key: &str, fallback: PathBuf| -> Result<PathBuf> {
            match params.get(key) {
                Some(v) => absolute(v),
                None => Ok(fallback),
            }
        };
        let runtime_target = path("--runtime-target", root.join("build/runtime-target"))?;
        let engine_target = path("--engine-target", root.join("build/target"))?;
        let binaries = path("--binaries", root.join("build/binaries"))?;
        let jobs = params
            .get("--jobs")
            .map(|v| v.to_str().and_then(|s| s.parse().ok()))
            .unwrap_or(Some(2))
            .filter(|v| (1..=32).contains(v))
            .ok_or("并发数应为 1 到 32 之间的整数。")?;
        let cargo = match params.get("--cargo") {
            Some(path) => absolute(path)?.into_os_string(),
            None => env::var_os("CARGO").unwrap_or_else(|| "cargo.exe".into()),
        };
        let skip_engines = flags.contains("--skip-engines");
        let reuse = flags.contains("--reuse-binaries");
        check(
            !(reuse && skip_engines),
            "复用平铺二进制与复用旧引擎无需同时指定。",
        )?;
        check(!reuse || package, "仅 package 支持 --reuse-binaries。")?;
        let packaging = if package {
            let need = |name: &str| {
                params
                    .get(name)
                    .ok_or_else(|| format!("缺少参数 {name}。"))
                    .and_then(absolute)
            };
            let engine = need("--engine")?;
            let output = need("--output")?;
            let sevenzip = need("--sevenzip")?;
            let stage = path("--stage", output.join("stage"))?;
            check(
                stage != output
                    && stage != root
                    && output != root
                    && stage != binaries
                    && output != binaries,
                "暂存目录、发布目录、二进制目录和仓库应互相区分。",
            )?;
            Some(Package {
                engine,
                stage,
                output,
                sevenzip,
            })
        } else {
            None
        };
        check(
            binaries != runtime_target.join("release")
                && binaries != engine_target.join("release")
                && binaries != root
                && engine_target != root
                && runtime_target != root,
            "请使用单独的构建目标与平铺目录，避免覆盖编译中的可执行文件。",
        )?;
        Ok(Self {
            root,
            binaries,
            runtime_target,
            engine_target,
            cargo,
            jobs,
            offline: flags.contains("--offline"),
            dry: flags.contains("--dry-run"),
            skip_engines,
            reuse,
            packaging,
        })
    }

    fn run(&self, step: &str, cmd: &mut Command) -> Result<()> {
        println!("{step}");
        if self.dry {
            print!("  {:?}", cmd.get_program());
            for arg in cmd.get_args() {
                print!(" {arg:?}");
            }
            println!();
            return Ok(());
        }
        let status = cmd.status().map_err(|e| {
            format!(
                "{step} 无法启动，系统代码 {}。",
                e.raw_os_error().unwrap_or_default()
            )
        })?;
        if !status.success() {
            return Err(format!(
                "{step} 未通过，返回码 {}。",
                status.code().unwrap_or(-1)
            ));
        }
        Ok(())
    }

    fn version(&self) -> Result<String> {
        let path = self.root.join("desktop/resources/app/package.json");
        if self.dry && !path.exists() {
            return Ok("0.177.4-c10".into());
        }
        regular(&path)?;
        let data = fs::read(path).map_err(|_| "读取 Studio 应用清单失败。")?;
        let package: Value =
            serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data))
                .map_err(|_| "应用版本清单格式错误。")?;
        let v = package["version"].as_str().ok_or("缺少应用版本号。")?;
        let part = v
            .strip_prefix("0.177.4-c")
            .ok_or("Studio 版本与固定引擎不匹配。")?;
        check(
            part.parse::<u16>()
                .is_ok_and(|n| n > 0 && n.to_string() == part),
            "版本编号须为 1 至 65535。",
        )?;
        Ok(v.into())
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.is_empty() || args.iter().any(|s| s == "--help" || s == "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    let c = Options::parse(args.into_iter())?;
    let version = c.version()?;
    if c.dry {
        println!("只读演练，以下步骤不会执行。");
    } else {
        check(
            cfg!(all(target_arch = "x86_64", target_os = "windows")),
            "需要 Windows x64 MSVC 开发环境。",
        )?;
        folder(&c.root, false)?;
        if let Some(p) = &c.packaging {
            assemble::preflight(p)?;
        }
    }
    if !c.reuse {
        compile::build(&c, &version)?;
    }
    if let Some(p) = &c.packaging {
        assemble::package(&c, p, &version)?;
    }
    if c.dry {
        println!("构建计划检查通过。");
    }
    Ok(())
}

fn main() {
    if let Err(reason) = run() {
        eprintln!("构建未完成：{reason}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn opts(items: &[&str]) -> Options {
        Options::parse(items.iter().map(OsString::from)).unwrap()
    }

    #[test]
    fn engine_flags_match() {
        let c = opts(&[
            "build",
            "--offline",
            "--jobs",
            "2",
            "--dry-run",
            "--root",
            r"C:\测试 工作\仓库",
        ]);
        assert_eq!(c.engine_target, c.root.join(r"build\target"));
        let cmd = compile::build_command(&c, "build/official/native-rs", true, "0.177.4-c10", None)
            .unwrap();
        let args = cmd
            .get_args()
            .map(|s| s.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            &args[..7],
            [
                "build",
                "--release",
                "--locked",
                "--offline",
                "--jobs",
                "2",
                "--manifest-path"
            ]
        );
        let env: BTreeMap<_, _> = cmd
            .get_envs()
            .filter_map(|(k, v)| {
                v.map(|s| {
                    (
                        k.to_string_lossy().to_string(),
                        s.to_string_lossy().to_string(),
                    )
                })
            })
            .collect();
        assert_eq!(env["CARGO_INCREMENTAL"], "0");
        assert_eq!(env["RUST_MIN_STACK"], "33554432");
        assert!(env["_CL_"].contains("/experimental:deterministic"));
        assert!(env["AWS_LC_SYS_CFLAGS"].contains("=studio-build"));
        assert_eq!(env["CARGO_ENCODED_RUSTFLAGS"].split('\u{1f}').count(), 3);
        assert!(env["CARGO_ENCODED_RUSTFLAGS"].ends_with(r"C:\测试 工作\仓库=/build/codex-studio"));
    }

    #[test]
    fn no_digest_in_first_build() {
        let c = opts(&[
            "build",
            "--dry-run",
            "--root",
            r"C:\示例",
            "--runtime-target",
            r"C:\临时\目标",
        ]);
        let key = OsStr::new("STUDIO_PAYLOAD_SHA256");
        let first =
            compile::build_command(&c, "crates/setup-rs", false, "0.177.4-c10", None).unwrap();
        let second = compile::build_command(
            &c,
            "crates/setup-rs",
            false,
            "0.177.4-c10",
            Some(&"9".repeat(64)),
        )
        .unwrap();
        assert!(first.get_envs().any(|(k, v)| k == key && v.is_none()));
        assert!(
            second
                .get_envs()
                .any(|(k, v)| k == key && v == Some(OsStr::new(&"9".repeat(64))))
        );
        assert!(
            second
                .get_envs()
                .any(|(k, v)| k == "CARGO_TARGET_DIR" && v == Some(c.runtime_target.as_os_str()))
        );
    }

    #[test]
    fn reject_ambiguous_options() {
        for args in [
            vec!["build", "--jobs", "0"],
            vec!["build", "--jobs", "33"],
            vec!["package", "--engine"],
            vec!["build", "--reuse-binaries"],
            vec!["build", "--stage", "foo"],
            vec!["build", "--jobs", "--dry-run"],
            vec!["build", "--binaries", r"C:\test", "--root", r"C:\test"],
            vec!["build", "--offline", "--offline"],
            vec!["package", "--nsis", "legacy.exe"],
        ] {
            assert!(Options::parse(args.into_iter().map(OsString::from)).is_err());
        }
    }

    #[test]
    fn dry_run_writes_nothing() {
        let root = std::env::temp_dir().join(format!("不应新建-{}", std::process::id()));
        assert!(!root.exists());
        let args = [
            "package",
            "--dry-run",
            "--offline",
            "--engine",
            "engine",
            "--output",
            "out",
            "--sevenzip",
            r"C:\7-Zip\7z.exe",
            "--root",
        ];
        let c = Options::parse(
            args.into_iter()
                .map(OsString::from)
                .chain([root.clone().into_os_string()]),
        )
        .unwrap();
        let version = c.version().unwrap();
        compile::build(&c, &version).unwrap();
        let package = c.packaging.as_ref().unwrap();
        assemble::package(&c, package, &version).unwrap();
        assert!(!root.exists());
    }
}
