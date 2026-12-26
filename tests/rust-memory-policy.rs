//! 由 memory.rs 仅在 cargo test 下加载。只构造临时目录、模拟窗口拓扑和时间，
//! 不枚举桌面，不施加物理内存压力，也不调用进程工作集整理。
use super::*;
use std::fs::{self, File, FileTimes};

#[test]
fn observation_window_and_cooldown() {
    let t = 1_780_000_000_000_i64;
    let minute = 60_000;
    let h = json!({"state":"hidden","at":t});
    assert_eq!(plan(&V::Null, t), Some(false));
    assert_eq!(plan(&h, t + 5 * minute - 1), None);
    assert_eq!(plan(&h, t + 5 * minute), Some(true));
    assert_eq!(plan(&h, t + 7 * minute), Some(true));
    assert_eq!(plan(&h, t + 7 * minute + 1), Some(false));
    assert_eq!(plan(&h, t - minute), Some(false));
    let done = json!({"state":"trimmed","at":t});
    assert_eq!(plan(&done, t + 45 * minute - 1), None);
    assert_eq!(plan(&done, t + 45 * minute), Some(false));
    for state in ["visible", "busy", "small", "skip", "unknown"] {
        let v = json!({"state":state,"at":t});
        assert_eq!(plan(&v, t + 10 * minute - 1), None);
        assert_eq!(plan(&v, t + 10 * minute), Some(false));
    }
}

#[test]
fn both_preferences_required() {
    for stats in [false, true] {
        for trim in [false, true] {
            let s = json!({"usageStats":stats,"reduceIdleMemory":trim});
            assert_eq!(enabled(&s), stats && trim)
        }
    }
    assert!(!enabled(&V::Null));
    assert!(!enabled(
        &json!({"usageStats":"true","reduceIdleMemory":true})
    ));
}

#[test]
fn only_direct_renderer_children() {
    let row = |pid, parent, line: Option<&str>| Item {
        pid,
        parent,
        image: None,
        line: line.map(String::from),
    };
    let all: ItemMap = [
        row(1, 0, Some("ChatGPT.exe")),
        row(2, 1, Some("ChatGPT.exe --type=renderer --lang=zh-CN")),
        row(3, 1, Some("ChatGPT.exe --type=gpu-process")),
        row(4, 1, Some("ChatGPT.exe --type=utility")),
        row(5, 2, Some("ChatGPT.exe --type=renderer")),
        row(6, 1, Some("ChatGPT.exe --type=renderer-helper")),
        row(7, 1, None),
        row(8, 7, Some("ChatGPT.exe --type=renderer")),
        row(9, 17, Some("ChatGPT.exe --type=renderer")),
        row(10, 1, Some("ChatGPT.exe --example=--type=renderer")),
    ]
    .into_iter()
    .map(|item| (item.pid, item))
    .collect();
    for item in all.values() {
        assert_eq!(
            eligible(&all, item),
            item.pid == 2,
            "误判模拟进程 {}",
            item.pid
        );
    }
}

#[test]
fn recent_usage_and_empty_log_block() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let ctx = App {
        root: root.clone(),
        home: root.join("home"),
        store: root.join("store"),
        sqlite: root.join("sqlite"),
        local: root.clone(),
    };
    let t = 1_780_000_000_000_i64;
    let folder = ctx.live().join("usage-v1");
    assert!(!quiet(&ctx, t));
    fs::create_dir_all(&folder).unwrap();
    assert!(!quiet(&ctx, t));
    let old = File::create(folder.join("old.jsonl")).unwrap();
    let times = |age: u64| {
        FileTimes::new()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_millis(t as u64 - age))
    };
    old.set_times(times(300_000)).unwrap();
    assert!(quiet(&ctx, t));
    let other = File::create(folder.join("other.jsonl")).unwrap();
    other.set_times(times(299_999)).unwrap();
    assert!(!quiet(&ctx, t));
    other.set_times(times(700_000)).unwrap();
    assert!(quiet(&ctx, t));
    fs::create_dir(folder.join("invalid.jsonl")).unwrap();
    assert!(!quiet(&ctx, t));
}
