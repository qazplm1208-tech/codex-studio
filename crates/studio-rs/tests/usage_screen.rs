//! 用相同的、本地生成的匿名用量，逐字段核对页面按需汇总、完整查询与分项回退。
use codex_studio_runtime::{App, V, VERSION, history, json, key, operations, revisions};
use std::{
    fs,
    io::{BufWriter, Write},
    time::Instant,
};

const CURRENT_STRIDE: usize = 16;

fn fixture(size: usize) -> (tempfile::TempDir, App, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let app = App {
        root: root.clone(),
        local: root.clone(),
        home: root.join("home"),
        sqlite: root.join("home"),
        store: root.join("store"),
    };
    let folder = app.live().join("usage-v1");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(&app.home).unwrap();
    fs::write(
        app.prefs(),
        br#"{"usageStats":true,"historyIndex":false,"routeMonitor":false,"autoProbe":false}"#,
    )
    .unwrap();
    let day = "2026-12-22";
    let t = history::midnight(chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap()).unwrap()
        + 3600000;
    let out =
        fs::File::create_new(folder.join(format!("usage-{day}-{}.jsonl", "a".repeat(32)))).unwrap();
    let mut log = BufWriter::new(out);
    for i in 0..size {
        let thread = key("thread", &format!("thread-{}", i % 137));
        let turn = key("turn", &format!("turn-{}", i / 3));
        let input = 41328 + i % 2200;
        let missing = i % 41 == 21;
        let mut cache = json!({
            "schema":1,"first":false,"change":"append","previousInput":40128,
            "matchedItems":48,"previousItems":48,"toolsChanged":false,"windowChanged":false,
            "tools":{"workspace":{"calls":1,"results":1,"bytes":6321}},
            "budget":{"v":1,"local":input,"estimate":input+500,"anchored":true,"protected":7,"savedBytes":912},
            "fresh":{"schema":1,"bytes":9600,"tools":{"workspace":{"calls":1,"results":1,"bytes":6331}}}
        });
        if i % 137 % 5 == 1 {
            cache["parent"] = json!(key("thread", "thread-0"));
        }
        if i % 17 == 4 {
            cache = json!({"test":{"schema":1}});
        }
        if i % 19 == 9 {
            cache = V::Null;
        }
        let build = if i % CURRENT_STRIDE == 0 {
            VERSION.to_owned()
        } else {
            format!("0.177.4-c{}", 1 + i % 15)
        };
        let row = json!({
            "v":1,"at":t+i as i64,"thread":thread,"turn":turn,"root":turn,
            "response":key("response",&format!("run-{i}")),"role":if i%137%5==1{"agent"}else{"main"},
            "client":"official","kind":if i%203==0{"compact"}else{"sample"},
            "build":build,"model":format!("sample-{}",i%19),
            "effort":if i%3==2{"high"}else{"medium"},"template":"v3","tier":if i%7==5{"fast"}else{"default"},
            "input":input,"cached":if missing ||i%8==5 {0}else{38912},"cacheReported":!missing,
            "output":672,"reasoning":61,"write":0,"total":input+672,"incomplete":i%76==0,
            "cache":cache,"route":{"endStatus":"completed","completed":true}
        });
        writeln!(log, "{row}").unwrap();
        if i % 11 == 7 {
            writeln!(log, "{row}").unwrap();
        }
    }
    writeln!(log, "{{").unwrap();
    drop(log);
    (dir, app, day.to_string())
}
fn compare(app: &App, a: &V) -> V {
    let full = operations::query(app, a).unwrap();
    let quick = operations::usage_page(app, a, false).unwrap();
    for (k, v) in quick.as_object().unwrap() {
        assert_eq!(v, &full[k], "按需读取和完整报表的 {k} 字段不同。");
    }
    for field in [
        "总计",
        "会话数",
        "任务轮数",
        "开始日期",
        "结束日期",
        "按日期",
        "按版本",
        "额度快照",
        "统计覆盖",
        "忽略异常",
        "无法读取的文件",
        "allowance",
    ] {
        assert!(quick.get(field).is_some(), "页面缺少字段 {field}");
    }
    let group = match a["detail"].as_str().unwrap() {
        "speed" => "按服务档位",
        "model" => "按模型",
        "type" => "按请求类型",
        _ => "records",
    };
    assert_eq!(quick[group], full[group]);
    assert!(quick.get("缓存健康").is_none());
    assert_eq!(
        operations::usage_page(app, a, true).unwrap(),
        full,
        "缓存诊断必须使用完整口径"
    );
    quick
}
#[test]
fn page_groups_filters_and_switch() {
    let rows = 383;
    let (_dir, app, d) = fixture(rows);
    for view in ["models", "builds", "quota", "model", "speed", "type"] {
        let mut a =
            json!({"view":"usage","period":"custom","from":d,"to":d,"family":true,"detail":view});
        compare(&app, &a);
        a["page"] = json!(1);
        compare(&app, &a);
        a["build"] = json!(VERSION.strip_prefix("0.177.4-").unwrap());
        let filtered = compare(&app, &a);
        assert_eq!(
            filtered["总计"]["请求"],
            json!(rows.div_ceil(CURRENT_STRIDE)),
            "版本筛选必须只命中当前版本的去重样本"
        );
    }
    let args = json!({"view":"usage","period":"custom","from":d,"to":d,"detail":"models","family":true,"thread":&key("thread","thread-0")[..12]});
    compare(&app, &args);
    revisions::cli(&app, &["off".into(), "B02".into()]).unwrap();
    assert_eq!(
        operations::usage_page(&app, &args, false).unwrap(),
        operations::query(&app, &args).unwrap()
    );
    revisions::cli(&app, &["on".into(), "B02".into()]).unwrap();
    compare(&app, &args);
}

#[test]
#[ignore = "交替运行完整与按需查询，需在系统空闲时单独测量"]
fn benchmark_screen() {
    let size = 16000;
    let (_dir, app, d) = fixture(size);
    let a =
        json!({"view":"usage","period":"custom","from":d,"to":d,"family":true,"detail":"models"});
    compare(&app, &a);
    let mut reference = None;
    for round in 0..9 {
        for step in 0..2 {
            let quick = (round + step) % 2 == 0;
            let action = if quick { "on" } else { "off" };
            revisions::cli(&app, &[action.into(), "B02".into()]).unwrap();
            let begin = Instant::now();
            let report = operations::usage_page(&app, &a, false).unwrap();
            let micros = begin.elapsed().as_micros();
            let core = json!([
                report["records"],
                report["总计"],
                report["按日期"],
                report["统计覆盖"],
                report["会话数"],
                report["任务轮数"]
            ]);
            assert_eq!(reference.get_or_insert_with(|| core.clone()), &core);
            assert_eq!(report["总计"]["请求"], size);
            println!(
                "用量页对照 {}",
                json!({"round":round,"enabled":quick,"rows":size,"us":micros,"bytes":serde_json::to_vec(&report).unwrap().len()})
            );
        }
    }
}
