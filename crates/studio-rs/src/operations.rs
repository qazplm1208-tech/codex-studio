//! 应用与命令行共用的本机操作。视图只能走只读分支；写入、启动和付费操作均有独立入口。
use crate::{
    App, Res, V, VERSION, flag, history, jobs, json, monitor, now, settings, string, usage,
};

pub(crate) fn memory_record(memory: V) -> Option<V> {
    if memory["state"] == "trimmed"
        && memory["at"]
            .as_i64()
            .is_some_and(|t| (1..1i64 << 53).contains(&t))
    {
        let count = |k: &str| memory[k].as_u64().filter(|n| *n < 1 << 44).unwrap_or(0);
        Some(json!({"state":"trimmed","at":memory["at"],"trimmed":count("trimmed").min(2),"before":count("before"),"after":count("after")}))
    } else {
        None
    }
}

pub fn preferences(ctx: &App) -> Res<V> {
    let values = ctx.config()?;
    let mut data = settings::visible(&values);
    let grade = monitor::quota(ctx, &values, now());
    let last = monitor::brief(ctx, &values);
    if let Some(memory) = memory_record(monitor::mark(ctx, "memoryLast")) {
        data["memory"] = memory;
    }
    let caution = flag(&grade["low"]) || (flag(&values["autoProbe"]) && flag(&grade["blocked"]));
    for section in data["layout"].as_array_mut().into_iter().flatten() {
        for entry in section["items"].as_array_mut().into_iter().flatten() {
            match string(&entry["tool"]) {
                "studio_routes" if last.is_object() => {
                    entry["description"] = json!(format!(
                        "自动检查 {} · 过去 24 小时：{} / {} 条有返回标识，{} 条不同，{} 条疑似降档。",
                        history::local_time(crate::millis(&last["at"])),
                        last["known"],
                        last["total"],
                        last["mismatch"],
                        last["lower"]
                    ))
                }
                "studio_usage" if caution => entry["description"] = json!(monitor::warning(&grade)),
                _ => (),
            }
        }
    }
    Ok(data)
}

// 同参在途请求由标准管道接收端合并。不保存已经结束的用量报表。
fn report(ctx: &App, a: &V, view: usage::View) -> Res<V> {
    if !matches!(
        string(&a["detail"]),
        "" | "overview"
            | "issues"
            | "requests"
            | "uncached"
            | "threads"
            | "turns"
            | "tasks"
            | "agents"
            | "models"
            | "builds"
            | "quota"
            | "speed"
            | "type"
            | "tool"
            | "model"
    ) {
        return Err("请选择有效的视图。".into());
    }
    let mut data = usage::collect_view(ctx, a, view)?;
    let values = ctx.config()?;
    data["allowance"] = monitor::quota(ctx, &values, now());
    if matches!(string(&a["period"]), "" | "today")
        && string(&a["thread"]).is_empty()
        && string(&a["build"]).is_empty()
    {
        data["routeHint"] = monitor::brief(ctx, &values);
    }
    Ok(data)
}

/// 界面只计算本页需要的分组；对外查询和命令行始终提供完整字段。
pub fn usage_page(ctx: &App, a: &V, cache: bool) -> Res<V> {
    settings::validate("studio_query", a)?;
    if a["view"] != "usage" {
        return Err("请选择用量统计。".into());
    }
    let view = if cache {
        usage::View::Cache
    } else if crate::revisions::enabled(ctx, "B02") {
        usage::View::Usage
    } else {
        usage::View::Full
    };
    report(ctx, a, view)
}
#[cfg(feature = "storage")]
fn storage(ctx: &App, name: &str, a: &V) -> Res<V> {
    let mut result =
        studio_storage::execute(&ctx.root, &ctx.home, &ctx.sqlite, &ctx.store, name, a)?;
    if name == "studio_query" && matches!(string(&a["view"]), "tasks" | "preview") {
        let grade = monitor::quota(ctx, &ctx.config()?, now());
        if let Some(items) = result.get_mut("items").and_then(V::as_array_mut) {
            for x in items {
                if let Some(hint) = x.get_mut("hint").filter(|h| h.is_object()) {
                    hint["expensive"] =
                        json!(flag(&hint["large"]) && (flag(&hint["idle"]) || flag(&grade["low"])))
                }
            }
        }
        result["allowance"] = grade;
    }
    Ok(result)
}
#[cfg(not(feature = "storage"))]
fn storage(_: &App, _: &str, _: &V) -> Res<V> {
    Err("本构建不含存储组件。".into())
}

pub fn query(ctx: &App, a: &V) -> Res<V> {
    settings::validate("studio_query", a)?;
    #[cfg(feature = "storage")]
    if a["view"] == "preview" && crate::revisions::enabled(ctx, "F02") {
        let mut data =
            studio_storage::preview_page(&ctx.root, &ctx.home, &ctx.sqlite, &ctx.store, a)?;
        data["allowance"] = monitor::quota(ctx, &ctx.config()?, now());
        return Ok(data);
    }
    match string(&a["view"]) {
        "usage" => report(ctx, a, usage::View::Full),
        "status" => jobs::status(ctx),
        "performance" => crate::performance::read(ctx),
        "tasks" | "preview" | "snapshots" | "verify" => storage(ctx, "studio_query", a),
        _ => Err("不支持该视图。".into()),
    }
}
/// 只有本进程原版主框架可请求导航。不接收真实 UUID，不启动第二个窗口。
pub fn sidebar_call(ctx: &App, name: &str, a: &V) -> Res<V> {
    #[cfg(feature = "storage")]
    if name == "studio_glass" {
        return crate::appearance::save_glass(ctx, a);
    }
    #[cfg(feature = "storage")]
    if name == "studio_feedback" {
        return crate::feedback::sidebar(ctx, a);
    }
    #[cfg(feature = "storage")]
    if name == "studio_appearance" {
        return crate::appearance::sidebar(ctx, a);
    }
    if name == "studio_revision" {
        let mut result = crate::revisions::sidebar(ctx, a)?;
        if a["id"] == "F03" {
            result["feedbackEntry"] = if flag(&a["enabled"]) {
                json!(crate::page::feedback_entry(false))
            } else {
                json!("")
            };
        }
        return Ok(result);
    }
    #[cfg(feature = "storage")]
    if matches!(name, "studio_open" | "studio_continue") {
        settings::validate(name, a)?;
        let copy = name == "studio_continue";
        let id =
            studio_storage::sidebar_target(&ctx.root, &ctx.home, &ctx.sqlite, &ctx.store, a, copy)?;
        return Ok(json!({
            "created":copy, "opened":false,
            "thread":&crate::key("thread",&id)[..12], "localThreadId":id
        }));
    }
    call(ctx, name, a)
}

pub fn call(ctx: &App, name: &str, a: &V) -> Res<V> {
    settings::validate(name, a)?;
    match name {
        "studio_settings_read" => preferences(ctx),
        "studio_settings_update" => {
            let old = ctx.config()?;
            let values = settings::change(ctx, a)?;
            let _ = monitor::rearm(ctx, &old, &values, now());
            Ok(json!({"values":values}))
        }
        "studio_home" | "studio_usage" | "studio_routes" | "studio_cache" | "studio_resume"
        | "studio_computer" | "studio_performance" | "studio_updates" => {
            let v = if name == "studio_usage" {
                "home"
            } else {
                &name[7..]
            };
            Ok(json!({"route":v,"version":VERSION}))
        }
        "studio_halt" => crate::background::authorization::control(ctx, a),
        "studio_bind" => crate::background::authorization::bind(ctx, a),
        "studio_view" => crate::page::render(ctx, string(&a["view"]), &a["state"]),
        "studio_route_scan" | "studio_route_read" => {
            monitor::scan(ctx, a, name == "studio_route_scan")
        }
        "studio_probe_once" => {
            let mut r = monitor::probe(ctx, a, false, now())?;
            if r.is_object() {
                r["notice"] = if flag(&r["ok"]) {
                    json!("抽测结果已保存。")
                } else {
                    r["reason"].clone()
                }
            }
            Ok(r)
        }
        "studio_clear_index" => {
            if !flag(&a["accept"]) {
                return Err("请确认仅清理本机用量索引。".into());
            }
            history::clear(ctx)
        }
        "studio_query" if a["view"] == "preview" => storage(ctx, name, a),
        "studio_query" => query(ctx, a),
        "studio_open" | "studio_continue" | "studio_export" => {
            let mut value = storage(ctx, name, a)?;
            value["notice"] = json!(match name {
                "studio_export" => format!("已核验并导出至 {}", string(&value["target"])),
                "studio_open" if flag(&value["requested"]) => "已请求打开原会话。".into(),
                "studio_continue" if flag(&value["requested"]) => "已创建新会话并请求打开。".into(),
                "studio_continue" => "笔记已写入新会话，请在历史记录中打开。".into(),
                _ => "请从历史记录中打开原会话。".into(),
            });
            Ok(value)
        }
        "studio_upgrade"
        | "studio_rollback"
        | "studio_cancel"
        | "studio_check"
        | "studio_release_page" => jobs::maintenance(ctx, name, a),
        _ => Err("此版本未提供该操作。".into()),
    }
}
