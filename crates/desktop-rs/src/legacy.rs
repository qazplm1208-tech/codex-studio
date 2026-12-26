//! 备用窗口首次启动时尝试沿用 c6、c7 的界面偏好。默认官方窗口没有这条路径。
//! 固定源只有 custom-ui；不打开官方界面资料、会话库、Cookie 或账号目录。
mod store;
pub(crate) use store::safe_dir;

use crate::app::Preferences;
use crate::protocol::valid;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
struct Old {
    theme: Option<String>,
    width: Option<f32>,
    fold: bool,
    pins: Vec<String>,
    collapse: BTreeMap<String, bool>,
    model: Option<String>,
    effort: Option<String>,
    voice_mode: Option<String>,
}

fn decode(raw: &[u8]) -> Option<Preferences> {
    if raw.is_empty() || raw.len() > 64_000 {
        return None;
    }
    let (format, bytes) = raw.split_first()?;
    let text = match format {
        1 => bytes.iter().copied().map(char::from).collect::<String>(),
        0 if bytes.len() % 2 == 0 => {
            let words = bytes
                .chunks_exact(2)
                .map(|v| u16::from_le_bytes([v[0], v[1]]))
                .collect::<Vec<_>>();
            String::from_utf16(&words).ok()?
        }
        _ => return None,
    };
    let old = serde_json::from_str::<Old>(&text).ok()?;
    let theme = old.theme.unwrap_or_else(|| "system".into());
    let width = old.width.unwrap_or(282.);
    let voice = match old.voice_mode.as_deref().unwrap_or("auto") {
        "auto" => "stream",
        "clip" => "once",
        "local" => "local",
        _ => return None,
    };
    let model = old.model.unwrap_or_default();
    let effort = old.effort.unwrap_or_default();
    if !matches!(theme.as_str(), "system" | "dark" | "light")
        || !(204.0..=400.0).contains(&width)
        || model.len() > 160
        || model.contains("://")
        || model.starts_with("sk-")
        || !model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-./:+".contains(&b))
        || !matches!(
            effort.as_str(),
            "" | "none"
                | "minimal"
                | "low"
                | "medium"
                | "high"
                | "xhigh"
                | "max"
                | "ultra"
                | "persistent"
        )
        || old.pins.len() > 512
        || old.collapse.len() > 512
    {
        return None;
    }
    let mut seen = HashSet::new();
    if !old.pins.iter().all(|s| valid(s) && seen.insert(s)) {
        return None;
    }
    let mut expanded = HashSet::new();
    let mut collapsed = HashSet::new();
    for (key, closed) in old.collapse {
        if key.is_empty()
            || key.len() > 160
            || key.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return None;
        }
        if closed {
            collapsed.insert(key);
        } else {
            expanded.insert(key);
        }
    }
    let prefs = Preferences {
        theme,
        width,
        voice: voice.into(),
        folded: old.fold,
        pinned: old.pins,
        collapsed,
        expanded,
        model,
        effort,
        ..Default::default()
    };
    (serde_json::to_vec(&prefs).ok()?.len() <= 64_000).then_some(prefs)
}

pub fn migrate(dir: &Path) -> Option<Preferences> {
    if !matches!(dir.join("rust-ui.json").symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
    {
        return None;
    }
    decode(&store::read(dir)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value as V, json};
    #[test]
    fn only_old_ui_fields_are_accepted() {
        for data in [
            json!({"theme":"light","permissions":"danger-full-access"}),
            json!({"theme":"other"}),
            json!({"voiceMode":"gateway"}),
            json!({"width":900}),
            json!({"pins":["a","a"]}),
            json!({"model":"https://example.invalid/test"}),
            json!({"effort":"tomorrow"}),
            json!({"collapse":{"project":"true"}}),
            json!({"unknown":1}),
            V::Null,
        ] {
            let mut b = vec![1];
            b.extend(data.to_string().as_bytes());
            assert!(decode(&b).is_none());
        }
        for (old, expected) in [("local", "local"), ("clip", "once"), ("auto", "stream")] {
            let data = json!({"voiceMode":old,"theme":"dark","width":400,"fold":true,"pins":["topic2","topic1"],"collapse":{"展开项目":false,"收起项目":true}});
            let bytes = std::iter::once(0)
                .chain(data.to_string().encode_utf16().flat_map(u16::to_le_bytes))
                .collect::<Vec<_>>();
            let p = decode(&bytes).unwrap();
            assert_eq!(p.voice, expected);
            assert_eq!(p.width, 400.);
            assert!(p.folded);
            assert_eq!(p.pinned, ["topic2", "topic1"]);
            assert!(p.collapsed.contains("收起项目"));
            assert!(p.expanded.contains("展开项目"));
        }
        for bytes in [
            vec![],
            vec![0, 1],
            vec![0, 0, 0xd8],
            vec![1; 64_001],
            vec![9, 123, 125],
        ] {
            assert!(decode(&bytes).is_none());
        }
    }

    #[test]
    fn synthetic_electron_compatibility() {
        // 取自断网 c7 测试副本：只写了合成的 settings 与同源干扰键 decoy。
        let temp = tempfile::tempdir().unwrap();
        let custom = temp.path().join("custom-ui");
        let db = custom.join("Local Storage/leveldb");
        std::fs::create_dir_all(&db).unwrap();
        std::fs::write(db.join("CURRENT"), b"MANIFEST-000001\n").unwrap();
        std::fs::write(db.join("LOCK"), []).unwrap();
        let manifest = hex::decode(concat!(
            "957cb9c5220001011a6c6576656c64622e4279746577697365436f6d70617261746f72020003020400"
        ))
        .unwrap();
        let log = hex::decode(concat!(
            "9a1bdc35170001010000000000000001000000010756455253494f4e01318f3534276901010200000000",
            "00000004000000010f5f66696c653a2f2f00016465636f7912017b227468656d65223a226c6967687422",
            "7d01125f66696c653a2f2f000173657474696e6773ea01017b227468656d65223a226461726b222c2277",
            "69647468223a3331332e352c22666f6c64223a747275652c226d6f64656c223a226770742d362e332d61",
            "73747261222c226566666f7274223a226d6178222c22766f6963654d6f6465223a22636c6970222c2263",
            "6f6c6c61707365223a7b2270726f6a65637431223a66616c73652c2270726f6a65637432223a74727565",
            "7d2c2270696e73223a5b2232363735363337352d323166352d343236322d386137302d63636463633938",
            "3231613239222c2262373532636432302d663664662d343432362d386331652d38646161663365656666",
            "6331225d7d01124d4554414143434553533a66696c653a2f2f0908abf0fc8e80c3f017010c4d4554413a",
            "66696c653a2f2f0c08abf0fc8e80c3f017108b02"
        ))
        .unwrap();
        std::fs::write(db.join("MANIFEST-000001"), manifest).unwrap();
        std::fs::write(db.join("000003.log"), log).unwrap();
        let result = migrate(&custom).unwrap();
        assert_eq!(result.theme, "dark");
        assert_eq!(result.voice, "once");
        assert_eq!(result.width, 313.5);
        assert_eq!(result.model, "gpt-6.3-astra");
        assert!(result.folded);
        assert_eq!(result.pinned.len(), 2);
        assert!(result.expanded.contains("project1") && result.collapsed.contains("project2"));
        // 完整验收还会使用同一隔离窗口生成的压缩、删除和跨日志样本，绝不默认查找本机旧库。
        let Some(path) = std::env::var_os("STUDIO_C7_PREF_FIXTURE") else {
            return;
        };
        let fixture = Path::new(&path);
        assert!(fixture.ends_with("ui-pref-lab/cases"));
        assert_eq!(
            std::fs::read(fixture.join("synthetic-only.txt")).unwrap(),
            b"studio-pref-c7-synthetic\n"
        );
        for label in [
            "initial",
            "overwrite",
            "large",
            "table",
            "unicode",
            "deleted",
        ] {
            let dir = fixture.join(label).join("custom-ui");
            if label == "deleted" {
                assert!(migrate(&dir).is_none());
                continue;
            }
            let result = migrate(&dir).unwrap_or_else(|| panic!("无法读取合成本地偏好：{label}"));
            assert_eq!(result.width, if label == "initial" { 313.5 } else { 399. });
            assert_eq!(
                result.theme,
                match label {
                    "initial" => "dark",
                    "unicode" => "light",
                    _ => "system",
                }
            );
            assert_eq!(
                result.voice,
                if label == "initial" { "once" } else { "local" }
            );
            assert_eq!(result.effort, "max");
            assert_eq!(
                result.pinned,
                [
                    "26756375-21f5-4262-8a70-ccdcc9821a29",
                    "b752cd20-f6df-4426-8c1e-8daaf3eeffc1"
                ]
            );
            assert!(result.expanded.contains("project1") && result.collapsed.contains("project2"));
            if label == "unicode" {
                assert!(result.expanded.contains("工作区乙"));
            }
            assert!(!dir.join("rust-ui.json").exists());
        }
    }
}
