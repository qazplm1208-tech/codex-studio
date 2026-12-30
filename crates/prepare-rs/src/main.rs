//! 从本机固定版本的 Git 对象生成独立构建树。补丁先在最小工作区重放、
//! 反向撤销并逐字节对照，再验证完整源码树。任何已有构建目录均不覆盖。
#![allow(non_snake_case)]
mod engine;
mod patch;
mod source;

use source::{
    checked_child, copy_module, digest, directory, extract, git, objects, regular, write_new,
};
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

const REVISION: &str = "50c90d2e9294930c2a5ee77eb106498f1e2a096e";
type Result<T> = std::result::Result<T, String>;
type Manifest = BTreeMap<String, String>;

struct Target {
    name: &'static str,
    sub: &'static str,
    modules: &'static [&'static str],
    patches: &'static [&'static str],
}

const LAYOUT: &[Target] = &[
    Target {
        name: "official",
        sub: "cx",
        modules: &["native-rs"],
        patches: &[
            "01-live-compact.patch",
            "02-instructions.patch",
            "03-native.patch",
            "04-context-official.patch",
            "05-compact-prefix.patch",
            "06-request-diagnostics.patch",
            "07-checkpoint-import.patch",
            "09-studio-full-access.patch",
            "10-route-signals.patch",
            "11-archive-lifetime.patch",
            "12-lazy-archive-usage.patch",
            "13-context-health.patch",
            "14-budget-official.patch",
            "15-fast-projection.patch",
            "16-archive-wire-official.patch",
            "17-workspace-read.patch",
            "18-prefix-official.patch",
            "19-cache-evidence.patch",
            "20-desktop-full-access.patch",
            "21-conversation-style.patch",
            "22-context-efficiency.patch",
            "23-quiet-and-context.patch",
            "24-official-tools.patch",
            "25-studio-swarm.patch",
            "26-long-style.patch",
            "27-repeated-workspace.patch",
            "28-prior-user.patch",
            "29-window-style-choice.patch",
            "30-quiet-iab.patch",
            "31-live-step-settings.patch",
            "32-stage-and-wait.patch",
            "33-stage-economics.patch",
            "34-tool-semantics.patch",
            "35-compact-evidence.patch",
            "36-stage-bundled.patch",
            "37-quiet-identity.patch",
            "38-workspace-hygiene.patch",
            "39-windows-read-encoding.patch",
            "40-workspace-overlap.patch",
            "41-studio-edit-boundary.patch",
            "42-studio-command-boundary.patch",
            "43-studio-boundary-fixes.patch",
            "44-studio-local-rename.patch",
            "45-studio-guard-io.patch",
            "46-studio-scope-language.patch",
            "47-studio-exact-bytes.patch",
            "48-studio-tool-ratings.patch",
            "49-studio-edit-formatting.patch",
            "50-studio-change-review.patch",
            "51-studio-scope-proposal.patch",
            "52-studio-agent-scope.patch",
            "53-studio-live-review.patch",
            "54-studio-command-accuracy.patch",
            "55-studio-mxc-ancestor.patch",
            "56-studio-review-plan.patch",
            "57-studio-incremental-tools.patch",
            "58-studio-review-context.patch",
            "59-studio-review-appeal.patch",
            "60-studio-appeal-queries.patch",
            "61-studio-review-opt-in.patch",
            "62-studio-appeal-terms.patch",
            "63-studio-review-human.patch",
            "64-studio-model-patches.patch",
            "65-studio-review-dialogue.patch",
            "66-studio-single-patch-review.patch",
        ],
    },
    Target {
        name: "custom",
        sub: "cx",
        modules: &["compact-rs"],
        patches: &[
            "01-live-compact.patch",
            "02-instructions.patch",
            "04-context-custom.patch",
            "05-compact-prefix.patch",
            "06-request-diagnostics.patch",
            "07-checkpoint-import.patch",
            "10-route-signals.patch",
            "11-archive-lifetime.patch",
            "13-context-health.patch",
            "14-budget-custom.patch",
            "15-fast-projection.patch",
            "16-archive-wire-custom.patch",
            "17-workspace-read.patch",
            "18-prefix-custom.patch",
            "19-cache-evidence.patch",
            "20-desktop-full-access.patch",
            "21-conversation-style.patch",
            "22-context-efficiency.patch",
            "23-quiet-and-context.patch",
            "24-custom-tools.patch",
            "25-studio-swarm.patch",
            "26-long-style.patch",
            "27-repeated-workspace.patch",
            "28-prior-user.patch",
            "29-window-style-choice.patch",
            "30-quiet-iab.patch",
            "31-live-step-settings.patch",
            "32-stage-and-wait.patch",
            "33-stage-economics.patch",
            "34-tool-semantics.patch",
            "35-compact-evidence.patch",
            "36-stage-bundled.patch",
            "37-quiet-identity.patch",
            "38-workspace-hygiene.patch",
            "39-windows-read-encoding.patch",
            "40-workspace-overlap.patch",
            "41-studio-edit-boundary.patch",
            "42-studio-command-boundary.patch",
            "43-studio-boundary-fixes.patch",
            "44-studio-local-rename.patch",
            "45-studio-guard-io.patch",
            "46-studio-scope-language.patch",
            "47-studio-exact-bytes.patch",
            "48-studio-tool-ratings.patch",
            "49-studio-edit-formatting.patch",
            "50-studio-change-review.patch",
            "51-studio-scope-proposal.patch",
            "52-studio-agent-scope.patch",
            "53-studio-live-review.patch",
            "54-studio-command-accuracy.patch",
            "55-studio-mxc-ancestor.patch",
            "56-studio-review-plan.patch",
            "57-studio-incremental-tools.patch",
            "58-studio-review-context.patch",
            "59-studio-review-appeal.patch",
            "60-studio-appeal-queries.patch",
            "61-studio-review-opt-in.patch",
            "62-studio-appeal-terms.patch",
            "63-studio-review-human.patch",
            "64-studio-model-patches.patch",
            "65-studio-review-dialogue.patch",
            "66-studio-single-patch-review.patch",
        ],
    },
    Target {
        name: "voice",
        sub: "upstream",
        modules: &["voice-rs", "stream-rs"],
        patches: &[],
    },
];

#[derive(Default)]
struct Options {
    root: Option<PathBuf>,
    upstream: Option<PathBuf>,
    engine_source: Option<PathBuf>,
    service: Option<PathBuf>,
    supplement: Option<PathBuf>,
    engine_output: Option<PathBuf>,
    variant: Option<String>,
    check: bool,
    verify: bool,
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Option<Options>> {
    let mut args = args.into_iter();
    let mut out = Options::default();
    while let Some(flag) = args.next() {
        let full = flag.to_str().ok_or("命令行参数不是有效的文字")?;
        let (name, inline) = full
            .split_once('=')
            .map_or((full, None), |(k, v)| (k, Some(v)));
        let mut value = || {
            inline
                .map(OsString::from)
                .or_else(|| args.next())
                .filter(|x| !x.is_empty() && !x.to_string_lossy().starts_with("--"))
                .ok_or_else(|| format!("{name} 缺少参数"))
        };
        match name {
            "-h" | "--help" => {
                println!(
                    "用法：StudioPrepare.exe --upstream <本机 openai/codex 仓库> [--root <Studio 源码目录>] [--variant all|official|custom|voice] [--check] [--verify-built]"
                );
                println!(
                    "--check 仅验证补丁可逆，不生成构建目录；--verify-built 另校对已有构建树。"
                );
                println!(
                    "固定引擎：StudioPrepare.exe --root <Studio 源码目录> --engine-source <固定目录或官方 .tgz> [--service <官方沙箱服务.exe>] --engine-output <新目录>"
                );
                println!(
                    "推荐 codex-npm-win32-x64-0.177.4.tgz 加独立服务。若 --engine-source 为官方 .tar.gz，还需 --supplement <上述 .tgz> 提供固定的 codex-package.json。"
                );
                println!(
                    "两种模式都只读本机输入。目录已包含对应服务时可省略 --service；不会覆盖已有输出。"
                );
                return Ok(None);
            }
            "--version" => {
                println!("StudioPrepare {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--root" if out.root.is_none() => out.root = Some(PathBuf::from(value()?)),
            "--upstream" if out.upstream.is_none() => out.upstream = Some(PathBuf::from(value()?)),
            "--engine-source" if out.engine_source.is_none() => {
                out.engine_source = Some(PathBuf::from(value()?))
            }
            "--service" if out.service.is_none() => out.service = Some(PathBuf::from(value()?)),
            "--supplement" if out.supplement.is_none() => {
                out.supplement = Some(PathBuf::from(value()?))
            }
            "--engine-output" if out.engine_output.is_none() => {
                out.engine_output = Some(PathBuf::from(value()?))
            }
            "--variant" if out.variant.is_none() => {
                let choice = value()?.into_string().map_err(|_| "构建类型无效")?;
                if choice != "all" && !LAYOUT.iter().any(|t| t.name == choice) {
                    return Err("构建类型应为 all、official、custom 或 voice".into());
                }
                out.variant = Some(choice)
            }
            "--check" if inline.is_none() => out.check = true,
            "--verify-built" if inline.is_none() => {
                out.check = true;
                out.verify = true
            }
            _ => return Err(format!("不支持的参数或重复选项：{name}")),
        }
    }
    if out.engine_source.is_some()
        || out.service.is_some()
        || out.engine_output.is_some()
        || out.supplement.is_some()
    {
        if out.engine_source.is_none() || out.engine_output.is_none() {
            return Err("准备固定引擎须同时指定 --engine-source 和 --engine-output".into());
        }
        if out.upstream.is_some() || out.variant.is_some() || out.check {
            return Err("引擎提取和源码准备是两条独立命令，请勿混用参数".into());
        }
        if let Some(root) = &out.root {
            engine::directory(root)?;
        }
    } else if out.upstream.is_none() {
        return Err("请用 --upstream 指定包含固定提交的本机 Git 仓库".into());
    }
    Ok(Some(out))
}

fn locate(root: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(value) = root {
        return directory(&value);
    }
    for start in [env::current_dir().ok(), env::current_exe().ok()]
        .into_iter()
        .flatten()
    {
        for path in start.ancestors() {
            if path.join("scripts/runtime-sources.json").is_file() && path.join("patches").is_dir()
            {
                return directory(path);
            }
        }
    }
    Err("找不到 Studio 源码目录，请使用 --root 指定".into())
}

fn root_ok(root: &Path) -> Result<serde_json::Value> {
    let scripts = checked_child(root, "scripts")?;
    let file = scripts.join("runtime-sources.json");
    let value = engine::json_file(&file)?;
    if value["commit"] != REVISION || value["codex"] != "0.177.4" {
        return Err("固定引擎版本或提交号不符，已停止".into());
    }
    Ok(value)
}

fn verify_tree(tree: &Path, manifest: &Manifest) -> Result<()> {
    for (file, sha) in manifest {
        let path = tree.join(file);
        if digest(&path)? != *sha {
            return Err(format!("源码文件与重放摘要不一致：{file}"));
        }
    }
    Ok(())
}

fn process(opt: Options) -> Result<()> {
    let root = locate(opt.root)?;
    let metadata = root_ok(&root)?;
    if let Some(source) = opt.engine_source {
        return engine::prepare(
            &root,
            &metadata,
            &source,
            opt.service.as_deref(),
            opt.supplement.as_deref(),
            opt.engine_output.as_deref().ok_or("缺少固定引擎输出位置")?,
        );
    }
    let src = directory(opt.upstream.as_deref().ok_or("缺少固定仓库")?)?;
    let hash = git(
        &src,
        &["rev-parse", "--verify", &format!("{REVISION}^{{commit}}")],
        None,
    )?;
    if String::from_utf8_lossy(&hash).trim() != REVISION {
        return Err("本机仓库没有指定的 0.177.4 提交".into());
    }
    let chosen = opt.variant.as_deref().unwrap_or("all");
    let variants: Vec<_> = LAYOUT
        .iter()
        .filter(|t| chosen == "all" || chosen == t.name)
        .collect();
    let build = root.join("build");
    if !opt.check {
        if !build.try_exists().map_err(|_| "检查本地构建目录失败")? {
            fs::create_dir(&build).map_err(|_| "创建构建目录失败")?;
        }
        let _ = checked_child(&root, "build")?;
        for t in &variants {
            if fs::symlink_metadata(build.join(t.name)).is_ok() {
                return Err(format!(
                    "已有构建目录 {}，请保留它并使用新的工作副本，或复用现有源码。",
                    t.name
                ));
            }
        }
    }
    // 检查模式全部使用临时目录。生成模式使用同卷的随机暂存目录，校验完成后再重命名。
    let parent = if opt.check {
        directory(&env::temp_dir())?
    } else {
        directory(&build)?
    };
    let temp = tempfile::Builder::new()
        .prefix("studio-prepare-")
        .tempdir_in(&parent)
        .map_err(|_| "无法创建独立验证目录")?;
    let scratch = directory(temp.path())?;
    if scratch.parent() != Some(parent.as_path()) {
        return Err("临时目录不在预期位置".into());
    }
    let mut checked = Vec::new();
    let base_files = objects(&src, &["LICENSE", "NOTICE"])?;
    for t in &variants {
        let test = scratch.join(format!("check-{}", t.name));
        let (patches, manifest) = if t.patches.is_empty() {
            (Vec::new(), Manifest::new())
        } else {
            patch::verify(&root, &src, &test, t.patches)?
        };
        if !t.patches.is_empty() {
            println!(
                "{}：顺序应用及逆向恢复 {} 份补丁，覆盖 {} 个文件。",
                t.name,
                t.patches.len(),
                manifest.len()
            );
        } else {
            println!("{}：固定源码，无需追加补丁。", t.name);
        }
        if opt.verify {
            let target = checked_child(&checked_child(&root, "build")?, t.name)?;
            let tree = checked_child(&target, t.sub)?;
            verify_tree(&tree, &manifest)?;
            for (name, content) in &base_files {
                let file = tree.join(name);
                regular(&file)?;
                if fs::read(file).map_err(|_| "读取上游许可失败")? != *content {
                    return Err(format!("{} 的上游许可与原件不一致", t.name));
                }
            }
            for name in t.modules {
                copy_module(&root, &target, name, true)?
            }
            println!("{} 已生成源码的关键文件与本次验证结果一致。", t.name);
        }
        checked.push((patches, manifest));
    }
    if opt.check {
        return Ok(());
    }
    let bundle = scratch.join("codex.zip");
    let file = bundle.to_str().ok_or("暂存目录名称无效")?;
    git(
        &src,
        &[
            "archive",
            "--format=zip",
            &format!("--output={file}"),
            "--prefix=codex-rs/",
            &format!("{REVISION}:codex-rs"),
        ],
        None,
    )?;
    for (t, (patches, manifest)) in variants.iter().zip(&checked) {
        let variant = scratch.join(t.name);
        fs::create_dir(&variant).map_err(|_| "创建隔离构建变体失败")?;
        let tree = variant.join(t.sub);
        fs::create_dir(&tree).map_err(|_| "创建隔离源码目录失败")?;
        let count = extract(&bundle, &tree)?;
        for (name, source) in &base_files {
            write_new(&tree.join(name), source)?
        }
        if !patches.is_empty() {
            git(
                &tree,
                &["init", "--quiet", "-b", "codex/studio-build"],
                None,
            )?;
            for patch in patches {
                patch.apply(&tree, false, false)?
            }
            verify_tree(&tree, manifest)?;
        }
        for name in t.modules {
            copy_module(&root, &variant, name, false)?
        }
        println!(
            "{}：校验 {} 个上游源码文件和 {} 个本机模块。",
            t.name,
            count,
            t.modules.len()
        );
    }
    for t in &variants {
        let source = checked_child(&scratch, t.name)?;
        let dest = checked_child(&root, "build")?.join(t.name);
        if source.parent() != Some(scratch.as_path())
            || dest.parent() != Some(parent.as_path())
            || fs::symlink_metadata(&dest).is_ok()
        {
            return Err(format!("{} 的目标路径已有变化，未覆盖已有源码", t.name));
        }
        // Windows 上目录重命名不覆盖已有目标。暂存与目标路径均固定在当前构建目录。
        fs::rename(&source, &dest)
            .map_err(|_| format!("无法启用 {} 构建树，已有目录未改动", t.name))?;
        println!("已准备 {}", t.name);
    }
    Ok(())
}

fn main() {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let operation = if args
        .iter()
        .any(|s| s.to_string_lossy().starts_with("--engine-"))
    {
        "固定引擎"
    } else {
        "源码"
    };
    match parse(args).and_then(|v| v.map_or(Ok(()), process)) {
        Ok(()) => {}
        Err(e) => {
            eprintln!("{operation}准备失败：{e}");
            std::process::exit(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_services_apply_stage_extensions_once_in_order() {
        let sequence = [
            "32-stage-and-wait.patch",
            "33-stage-economics.patch",
            "34-tool-semantics.patch",
            "35-compact-evidence.patch",
            "36-stage-bundled.patch",
            "37-quiet-identity.patch",
            "38-workspace-hygiene.patch",
            "39-windows-read-encoding.patch",
            "40-workspace-overlap.patch",
            "41-studio-edit-boundary.patch",
            "42-studio-command-boundary.patch",
            "43-studio-boundary-fixes.patch",
            "44-studio-local-rename.patch",
            "45-studio-guard-io.patch",
            "46-studio-scope-language.patch",
            "47-studio-exact-bytes.patch",
            "48-studio-tool-ratings.patch",
            "49-studio-edit-formatting.patch",
            "50-studio-change-review.patch",
            "51-studio-scope-proposal.patch",
            "52-studio-agent-scope.patch",
            "53-studio-live-review.patch",
            "54-studio-command-accuracy.patch",
            "55-studio-mxc-ancestor.patch",
            "56-studio-review-plan.patch",
            "57-studio-incremental-tools.patch",
            "58-studio-review-context.patch",
            "59-studio-review-appeal.patch",
            "60-studio-appeal-queries.patch",
            "61-studio-review-opt-in.patch",
            "62-studio-appeal-terms.patch",
            "63-studio-review-human.patch",
            "64-studio-model-patches.patch",
            "65-studio-review-dialogue.patch",
            "66-studio-single-patch-review.patch",
        ];
        for name in ["official", "custom"] {
            let target = LAYOUT.iter().find(|t| t.name == name).unwrap();
            assert!(
                target.patches.windows(sequence.len()).any(|s| s == sequence),
                "{name} 的阶段补丁缺失或顺序错误"
            );
            for patch in sequence {
                assert_eq!(
                    target.patches.iter().filter(|&&p| p == patch).count(),
                    1,
                    "{name} 重复登记补丁：{patch}"
                );
            }
        }
        let voice = LAYOUT.iter().find(|t| t.name == "voice").unwrap();
        assert!(
            !voice.patches.iter().any(|p| sequence.contains(p)),
            "本组阶段补丁不应应用到听写组件"
        );
    }

    fn options(s: &str) -> super::Result<Option<Options>> {
        parse(s.split_whitespace().map(OsString::from))
    }
    #[test]
    fn cli() {
        let o = options("--root . --upstream=code --variant official --check")
            .unwrap()
            .unwrap();
        assert_eq!(o.variant.as_deref(), Some("official"));
        assert!(o.check);
        assert!(options("--upstream x --variant other").is_err());
        assert!(options("--variant all").is_err());
        assert!(options("--root --upstream xyz").is_err());
        assert!(options("--upstream x --check=true").is_err());
        assert!(options("--root . --engine-source x --engine-output y").is_ok());
        assert!(
            options(
                "--engine-source=a.tar.gz --supplement=n.tgz --service=s.exe --engine-output=y"
            )
            .is_ok()
        );
        assert!(
            options("--engine-source=a.tar.gz --supplement=a --supplement=b --engine-output=z")
                .is_err()
        );
        assert!(options("--supplement=a").is_err());
        for invalid in [
            "--engine-source x",
            "--engine-output y",
            "--service x",
            "--engine-source x --check --engine-output y",
            "--engine-source x --engine-output y --upstream z",
            "--engine-source x --engine-output y --service s --service t",
        ] {
            assert!(options(invalid).is_err(), "{invalid}");
        }
    }
}
