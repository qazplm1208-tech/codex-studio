use crate::{App, Res, V, VERSION, atomic, parse_json, small};
use serde_json::json;
use std::sync::{LazyLock, Mutex};

pub static PREFS: LazyLock<V> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../resources/settings.json")).expect("内置设置清单损坏")
});
pub static TOOLS: LazyLock<V> = LazyLock::new(|| {
    let mut tools: V = serde_json::from_str(include_str!("../resources/tools.json"))
        .expect("内置界面工具清单损坏");
    let uri = uri();
    for t in tools.as_array_mut().unwrap() {
        if t["name"] == "studio_settings_update" {
            t["inputSchema"]["properties"]["set"]["properties"] =
                PREFS["schema"]["properties"].clone();
        }
        if t["_meta"]["ui"]["resourceUri"].is_string() {
            t["_meta"]["ui"]["resourceUri"] = json!(uri)
        }
    }
    tools.as_array_mut().unwrap().push(json!({"name":"studio_view","title":"渲染本机视图","description":"生成当前应用页，仅读取本机数据",
 "inputSchema":{"type":"object","properties":{"view":{"type":"string","enum":["home","routes","cache","resume","computer","performance","swarm","updates","settings","feedback"]},"state":{"type":"object"}},"required":["view"],"additionalProperties":false},
 "annotations":{"title":"渲染本机视图","readOnlyHint":true,"destructiveHint":false,"openWorldHint":false},"_meta":{"ui":{"visibility":["app"]}}}));
    tools.as_array_mut().unwrap().push(json!({"name":"studio_release_page","title":"打开正式发布页","description":"在默认浏览器查看 Studio 的 GitHub 正式发布页",
 "inputSchema":{"type":"object","properties":{},"additionalProperties":false},
 "annotations":{"title":"打开正式发布页","readOnlyHint":false,"destructiveHint":false,"openWorldHint":true},"_meta":{"ui":{"visibility":["app"]}}}));
    tools
});
pub fn uri() -> String {
    format!("ui://codex-studio/{VERSION}/workspace")
}
static LOCK: Mutex<()> = Mutex::new(());

pub fn matches(p: &V, x: &V) -> bool {
    match p["type"].as_str() {
        Some("integer") => x.as_i64().is_some_and(|n| {
            n >= p["minimum"].as_i64().unwrap_or(i64::MIN)
                && n <= p["maximum"].as_i64().unwrap_or(i64::MAX)
        }),
        Some("boolean") => x.is_boolean(),
        Some("string") => x.as_str().is_some_and(|s| {
            !s.contains('\0')
                && s.encode_utf16().count() <= p["maxLength"].as_u64().unwrap_or(4096) as usize
                && p["enum"].as_array().is_none_or(|a| a.contains(x))
        }),
        Some("object") => {
            let Some(m) = x.as_object() else { return false };
            if m.len() < p["minProperties"].as_u64().unwrap_or(0) as usize {
                return false;
            }
            if let Some(required) = p["required"].as_array()
                && required
                    .iter()
                    .any(|k| !m.contains_key(k.as_str().unwrap_or_default()))
            {
                return false;
            }
            if p["properties"].is_null() {
                return m.len() <= 28
                    && m.values().all(|v| match v {
                        V::String(s) => s.len() < 512 && !s.contains('\0'),
                        V::Bool(_) => true,
                        V::Number(n) => n.as_u64().is_some_and(|n| n <= 30000),
                        _ => false,
                    });
            }
            m.iter()
                .all(|(k, v)| p["properties"].get(k).is_some_and(|spec| matches(spec, v)))
        }
        _ => false,
    }
}
pub fn validate(name: &str, args: &V) -> Res<()> {
    if TOOLS
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == name)
        .is_some_and(|t| matches(&t["inputSchema"], args))
    {
        Ok(())
    } else {
        Err("不支持的操作或界面参数。".into())
    }
}
fn parse(raw: &[u8]) -> Res<(V, V)> {
    let all = parse_json(raw)?;
    let m = all.as_object().ok_or("设置格式无效。")?;
    let mut val = PREFS["defaults"].clone();
    for (k, v) in m {
        // 旧轻量档沿用脚本内存策略，不再限制 GPU 预算。读取时不回写用户配置。
        if k == "performanceMode" && v == "light" {
            val[k] = json!("balanced");
            continue;
        }
        if let Some(spec) = PREFS["schema"]["properties"].get(k)
            && matches(spec, v)
        {
            val[k] = v.clone()
        }
    }
    Ok((all, val))
}
// 需要同时判断分项和普通偏好时，从同一份文件取得两个视图。
pub(crate) fn snapshot(ctx: &App) -> Res<(V, V)> {
    parse(&small(ctx.prefs(), 32768)?)
}
pub fn values(ctx: &App) -> Res<V> {
    Ok(snapshot(ctx)?.1)
}
pub(crate) fn original(ctx: &App) -> Res<V> {
    Ok(snapshot(ctx)?.0)
}
pub fn change(ctx: &App, args: &V) -> Res<V> {
    validate("studio_settings_update", args)?;
    let data = edit(ctx, |all| {
        for (k, v) in args["set"].as_object().ok_or("没有要保存的设置。")? {
            all[k] = v.clone()
        }
        Ok(())
    })?;
    Ok(parse(&data)?.1)
}

/// 偏好与单项回退共享同一个锁、版本检查和写入上限。只修改指定键，保留其他版本的配置。
pub(crate) fn edit(ctx: &App, apply: impl FnOnce(&mut V) -> Res<()>) -> Res<Vec<u8>> {
    let _guard = LOCK.lock().map_err(|_| "写入设置暂不可用。")?;
    // 跨进程互斥，避免两个原版窗口在同一时刻覆盖对方的设置。
    let p = ctx.prefs();
    let lock = ctx.root.join(".studio-settings.lock");
    let _handle = crate::file_lock(&lock)?;
    let raw = small(&p, 32768)?;
    let (mut all, _) = parse(&raw)?;
    let previous = all.clone();
    apply(&mut all)?;
    if previous == all {
        return Ok(raw);
    }
    let mut data = serde_json::to_vec_pretty(&all).map_err(|_| "保存设置失败。")?;
    data.push(b'\n');
    if data.len() > 32768 {
        return Err("设置过大，未保存。".into());
    }
    atomic(&p, &data, Some(&raw))?;
    Ok(data)
}
pub fn visible(values: &V) -> V {
    json!({"schema":PREFS["schema"],"layout":PREFS["layout"],"values":values})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_fields() {
        let m = &PREFS["defaults"];
        assert_eq!(m["performanceMode"], "full");
        let (raw, values) = parse(br#"{"performanceMode":"light"}"#).unwrap();
        assert_eq!(raw["performanceMode"], "light");
        assert_eq!(values["performanceMode"], "balanced");
        assert!(
            validate(
                "studio_settings_update",
                &json!({"set":{"performanceMode":"light"}})
            )
            .is_err()
        );
        assert_eq!(m.as_object().unwrap().len(), 41);
        for option in [
            "briefAgentReports",
            "stableCompactPrefix",
            "idleTrim",
            "quietComputer",
            "snapshotDelta",
            "earlyPreview",
            "taskMemory",
            "scopedAgents",
            "backgroundControls",
            "backgroundWeb",
        ] {
            assert_eq!(m[option], true);
            let (_, disabled) =
                parse(&serde_json::to_vec(&json!({(option):false})).unwrap()).unwrap();
            assert_eq!(disabled[option], false);
        }
        assert!(!m["autoProbe"].as_bool().unwrap());
        for (k, v) in m.as_object().unwrap() {
            assert!(matches(&PREFS["schema"]["properties"][k], v), "{k}")
        }
        for invalid in [
            json!({}),
            json!({"usageStats":"true"}),
            json!({"quotaFloor":101}),
            json!({"__proto__":true}),
        ] {
            assert!(validate("studio_settings_update", &json!({"set":invalid})).is_err())
        }
        assert!(
            validate(
                "studio_settings_update",
                &json!({"set":{"autoProbe":false,"quotaFloor":10}})
            )
            .is_ok()
        );
        assert!(
            TOOLS
                .as_array()
                .unwrap()
                .iter()
                .all(|x| x["_meta"]["ui"]["visibility"] == json!(["app"]))
        );
    }
    #[test]
    fn save_preserves_unknown() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let ctx = App {
            root: root.clone(),
            home: root.clone(),
            sqlite: root.clone(),
            store: root.clone(),
            local: root,
        };
        std::fs::write(
            ctx.prefs(),
            br#"{"userCustom":123,"mode":"classic","usageStats":true}"#,
        )
        .unwrap();
        change(&ctx, &json!({"set":{"usageStats":false}})).unwrap();
        let actual = crate::read_json(ctx.prefs(), 32768).unwrap();
        assert_eq!(actual["userCustom"], 123);
        assert_eq!(actual["mode"], "classic");
        assert_eq!(actual["usageStats"], false)
    }
}
