//! 仅向界面说明本机策略。不枚举浏览器、会话或登录状态，实际授权由每次工具调用核对。
use crate::{App, revisions, settings};

// 每行是一份已核验的官方原包及其内置运行组件。不同版本的组件长度可能完全相同。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Release {
    version: &'static str,
    package_sha: &'static str,
    node_bytes: u64,
    node_sha: &'static str,
}

const RELEASES: &[Release] = &[
    Release {
        version: "26.1218.6710.0",
        package_sha: "d98ac5f5b85e76103f81706838c31a6efb944c6ae358f1cfad10b2970bbdf912",
        node_bytes: 28_991_280,
        node_sha: "82f677499795b69f6c2e00f6421229901bfbb972ef2aa46a05f8a7bfdaf24f8c",
    },
    Release {
        version: "26.1218.14179.0",
        package_sha: "616b57398349bc3585363302bf6033517cb80a796fa4b2ee545b9415c12f2fd4",
        node_bytes: 28_991_280,
        node_sha: "1746c6eb93fce7b777249ad3085890ec73d55d5c9ca4b7dcf0e23759ad6edda0",
    },
];

pub fn policy(ctx: &App) -> &'static str {
    let Ok(raw) = settings::original(ctx) else {
        return "held";
    };
    if raw["quietComputer"] == false {
        return "unrestricted";
    }
    if !raw.get("quietComputer").is_none_or(|v| v == true)
        || !revisions::configured(&raw, "B09").unwrap_or(false)
    {
        return "held";
    }
    if supports_install(ctx) {
        "restricted"
    } else {
        "unverified"
    }
}

fn release(meta: &crate::V) -> Option<Release> {
    if meta["source"] != "official-msix-x64" {
        return None;
    }
    RELEASES.iter().copied().find(|r| {
        meta["version"] == r.version && meta["sha256"] == r.package_sha
    })
}

// 安装时核验的官方来源只决定能否展示策略，不能替代引擎对本次绑定的检查。
fn supports_install(ctx: &App) -> bool {
    let app = ctx.root.join("app");
    let Ok(meta) = crate::read_json(app.join("studio-version.json"), 32768) else {
        return false;
    };
    let node = app.join("resources/cua_node/bin/node_repl.exe");
    release(&meta).is_some_and(|r| verified_node(&node, r))
}

// 界面缓存同时绑定原包和文件标识。只换安装回执时不能沿用另一个版本的校验结果。
fn verified_node(node: &std::path::Path, expected: Release) -> bool {
    use std::sync::Mutex;
    static LAST: Mutex<Option<(String, Release)>> = Mutex::new(None);
    if !crate::plain(node) || node.metadata().map(|m| m.len()).ok() != Some(expected.node_bytes) {
        return false;
    }
    let Some(stamp) = crate::history::file_change(node) else {
        return false;
    };
    let Ok(mut checked) = LAST.lock() else {
        return false;
    };
    let key = (stamp, expected);
    if checked.as_ref() == Some(&key) {
        return true;
    }
    if crate::verify(node, expected.node_sha).is_err()
        || crate::history::file_change(node).as_ref() != Some(&key.0)
    {
        return false;
    }
    *checked = Some(key);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn receipt_must_match_one_complete_release() {
        for a in RELEASES {
            for b in RELEASES {
                let mut meta = json!({
                    "source":"official-msix-x64", "version":a.version, "sha256":b.package_sha
                });
                assert_eq!(release(&meta), (a == b).then_some(*a));
                meta["source"] = json!("other");
                assert!(release(&meta).is_none());
            }
        }
        assert!(release(&json!({"source":"official-msix-x64"})).is_none());
    }

    #[test]
    fn same_file_does_not_carry_verification_to_another_digest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.bin");
        std::fs::write(&path, b"abc").unwrap();
        let sample = Release {
            node_bytes: 3,
            node_sha: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ..RELEASES[0]
        };
        assert!(verified_node(&path, sample));
        assert!(verified_node(&path, sample));
        assert!(!verified_node(&path, Release { node_bytes: 4, ..sample }));
        assert!(!verified_node(&path, Release { node_bytes: 3, ..RELEASES[1] }));
        assert!(verified_node(&path, sample));
    }
}
