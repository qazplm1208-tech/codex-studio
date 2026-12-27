//! 所有 Rust 项目按原有目标目录串行调度，避免并发争用编译缓存。
use super::{Options, Result, folder, output::copy_verified, regular};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

const ENGINES: [(&str, &str); 4] = [
    ("build/custom/compact-rs", "codex-studio-app-server.exe"),
    ("build/official/native-rs", "codex-studio-native.exe"),
    ("build/voice/stream-rs", "studio-dictation-stream.exe"),
    ("build/voice/voice-rs", "studio-transcribe.exe"),
];
const NATIVE: [(&str, &[&str]); 7] = [
    ("crates/prepare-rs", &["StudioPrepare.exe"]),
    ("crates/package-rs", &["StudioPackage.exe"]),
    ("crates/archive-rs", &["StudioArchive.exe"]),
    ("crates/audio-rs", &["StudioVoice.exe"]),
    ("crates/desktop-rs", &["StudioDesktop.exe"]),
    (
        "crates/studio-rs",
        &["StudioRuntime.exe", "StudioLauncher.exe"],
    ),
    ("crates/setup-rs", &["StudioSetup.exe"]),
];

fn location(value: &Path) -> Result<String> {
    let text = value
        .to_str()
        .ok_or("构建目录无法表示为 UTF-8。")?
        .replace('/', "\\");
    if text.contains(['"', '\u{1f}', '\n', '\r']) {
        return Err("目录名包含不可用的字符。".into());
    }
    Ok(text
        .trim_start_matches(r"\\?\")
        .trim_end_matches('\\')
        .to_string())
}

// 某些 C 依赖会把含空格或很长的路径换成 Windows 短名。只映射长路径会让
// __FILE__ 的窄、宽字符串继续带上用户目录，必须在编译层分别处理两种前缀。
#[path = "../../windows-path.rs"]
mod windows_path;
use windows_path::short_prefix;
fn source_prefixes(user: &str, cache: &str) -> Vec<String> {
    let mut flags = vec![];
    for (value, stub) in [(cache, "cargo"), (user, "studio-build")] {
        for dir in [Some(value.to_owned()), short_prefix(value)]
            .into_iter()
            .flatten()
        {
            let map = format!("/pathmap:{dir}={stub}");
            if dir.chars().any(char::is_whitespace) {
                flags.push(format!("\"{map}\""))
            } else {
                flags.push(map)
            }
        }
    }
    flags
}
fn environment(c: &Options, cmd: &mut Command, engine: bool) -> Result<()> {
    let user = env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or("缺少 Windows 用户目录。")?;
    let home = env::var_os("CARGO_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| user.join(".cargo"));
    let user = location(&user)?;
    let cache = location(&home)?;
    let repo = location(&c.root)?;
    let rustflags = [
        format!("--remap-path-prefix={user}=/build/local"),
        format!("--remap-path-prefix={cache}=/build/cargo"),
        format!("--remap-path-prefix={repo}=/build/codex-studio"),
    ]
    .join("\u{1f}");
    let mappings = source_prefixes(&user, &cache);
    let flag = format!("/experimental:deterministic {}", mappings.join(" "));
    let prior = env::var("_CL_").unwrap_or_default();
    let cl = if prior.contains(&flag) {
        prior
    } else {
        format!("{flag} {prior}").trim().to_owned()
    };
    cmd.env("CARGO_ENCODED_RUSTFLAGS", rustflags)
        .env("CARGO_HOME", &home)
        .env(
            "CARGO_TARGET_DIR",
            if engine {
                &c.engine_target
            } else {
                &c.runtime_target
            },
        )
        .env("CARGO_NET_GIT_FETCH_WITH_CLI", "true")
        .env("CARGO_TERM_COLOR", "never")
        .env("CARGO_INCREMENTAL", "0")
        .env("CARGO_BUILD_JOBS", c.jobs.to_string())
        .env("CARGO_HTTP_TIMEOUT", "35")
        .env("CARGO_NET_RETRY", "2")
        .env("RUST_MIN_STACK", "33554432")
        .env("_CL_", cl)
        .env_remove("STUDIO_PAYLOAD_SHA256")
        .env_remove("STUDIO_HOST_SHA256")
        .env_remove("STUDIO_BUILD_VERSION")
        .env_remove("RUSTFLAGS");
    if engine {
        if mappings.iter().any(|v| v.contains('"')) {
            cmd.env("CC_SHELL_ESCAPED_FLAGS", "1");
        }
        cmd.env("AWS_LC_SYS_CFLAGS", &flag);
    }
    if c.offline {
        cmd.env("CARGO_NET_OFFLINE", "true");
    }
    Ok(())
}

pub fn build_command(
    c: &Options,
    sub: &str,
    engine: bool,
    version: &str,
    seal: Option<&str>,
) -> Result<Command> {
    let manifest = c.root.join(sub).join("Cargo.toml");
    if !c.dry {
        regular(&manifest)?;
        regular(&c.root.join(sub).join("Cargo.lock"))?;
    }
    let mut cmd = Command::new(&c.cargo);
    environment(c, &mut cmd, engine)?;
    cmd.arg("build").args(["--release", "--locked"]);
    if c.offline {
        cmd.arg("--offline");
    }
    cmd.arg("--jobs")
        .arg(c.jobs.to_string())
        .arg("--manifest-path")
        .arg(&manifest);
    // 原版和兼容服务生成用量条目时标明这次打包版本，不能沿用上个安装器的编号。
    if matches!(sub, "build/official/native-rs" | "build/custom/compact-rs") {
        cmd.env("STUDIO_BUILD_VERSION", version);
    }
    if matches!(sub, "crates/setup-rs" | "crates/bootstrap-rs") {
        cmd.env("STUDIO_BUILD_VERSION", version);
        if let Some(digest) = seal {
            cmd.env("STUDIO_PAYLOAD_SHA256", digest);
        }
    }
    Ok(cmd)
}

fn deliver(c: &Options, program: &str, engine: bool, as_name: &str) -> Result<()> {
    let src = if engine {
        &c.engine_target
    } else {
        &c.runtime_target
    };
    let from = src.join("release").join(program);
    let to = c.binaries.join(as_name);
    if c.dry {
        println!("  核对并复制 {} → {}", from.display(), to.display());
        return Ok(());
    }
    copy_verified(&from, &to)
}

pub fn build(c: &Options, version: &str) -> Result<()> {
    if !c.dry {
        folder(&c.binaries, true)?;
        folder(&c.runtime_target, true)?;
        folder(&c.engine_target, !c.skip_engines)?;
    }
    if c.skip_engines {
        println!("复用 4 个已经编译的固定服务和听写产物。");
    }
    for (source, program) in ENGINES {
        if !c.skip_engines {
            let mut cmd = build_command(c, source, true, version, None)?;
            c.run(&format!("编译固定引擎组件 {program}"), &mut cmd)?;
        }
        deliver(c, program, true, program)?;
    }
    for (source, list) in NATIVE {
        let mut cmd = build_command(c, source, false, version, None)?;
        c.run(&format!("编译 {}", list.join("、")), &mut cmd)?;
        for program in list {
            deliver(c, program, false, program)?;
        }
    }
    deliver(c, "StudioSetup.exe", false, "OfficialDesktop.exe")?;
    // 保留实际运行的编排工具，便于在相同工具链下复核。它不属于最终安装白名单。
    let me = env::current_exe().map_err(|_| "无法定位构建编排工具。")?;
    if c.dry {
        println!(
            "  构建工具保留到 {}",
            c.binaries.join("StudioBuild.exe").display()
        );
    } else {
        copy_verified(&me, &c.binaries.join("StudioBuild.exe"))?;
    }
    println!("平铺二进制目录：{}", c.binaries.display());
    Ok(())
}
