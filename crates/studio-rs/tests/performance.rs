//! 验收程序只对照已装配的两个版本。全程空账户、合成计数、隔离缓存，无需网络。
use codex_studio_runtime::{CREATE_NO_WINDOW, history::day, key, millis, now, read_json};
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
        Threading::GetProcessTimes,
    },
};
const ROWS: usize = 12000;
const CURRENT: &str = env!("CARGO_PKG_VERSION_PRE");
const BRIEF: &str = concat!(env!("CARGO_PKG_VERSION_PRE"), "-brief");
fn base(k: &str, v: &str) -> PathBuf {
    let root = PathBuf::from(env::var_os(k).expect("请指定完整的已校验程序目录"));
    assert!(root.is_absolute());
    let m = read_json(root.join("desktop/resources/app/package.json"), 4096).unwrap();
    assert_eq!(m["version"], v, "版本和测量条件不匹配");
    let settings = read_json(root.join("live-compact.json"), 32768).unwrap();
    assert_ne!(settings["autoProbe"], true, "只测关闭订阅抽测的隔离样本");
    root
}
fn child(program: &Path, tmp: &Path, legacy: bool) -> Command {
    let mut cmd = Command::new(program);
    let home = tmp.join("home");
    for k in ["Local", "cache", "home", "AppData/Local", "AppData/Roaming"] {
        fs::create_dir_all(tmp.join(k)).unwrap()
    }
    cmd.current_dir(tmp)
        .env_clear()
        .env("USERPROFILE", tmp)
        .env("LOCALAPPDATA", tmp.join("Local"))
        .env("APPDATA", tmp.join("AppData/Roaming"))
        .env("TEMP", tmp.join("cache"))
        .env("TMP", tmp.join("cache"))
        .env("CODEX_HOME", &home)
        .env("CODEX_SQLITE_HOME", &home)
        .env("NODE_NO_WARNINGS", "1")
        .env(
            "PATH",
            PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32"),
        )
        .creation_flags(CREATE_NO_WINDOW);
    for k in [
        "SystemRoot",
        "WINDIR",
        "SYSTEMDRIVE",
        "COMSPEC",
        "PATHEXT",
        "USERNAME",
        "ProgramFiles",
    ] {
        if let Some(x) = env::var_os(k) {
            cmd.env(k, x);
        }
    }
    if legacy {
        cmd.env("ELECTRON_RUN_AS_NODE", "1");
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    cmd
}
fn measure(child: &Child) -> (f64, f64, f64) {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    m.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut birth = FILETIME::default();
    let mut end = birth;
    let mut kernel = birth;
    let mut user = birth;
    unsafe {
        assert_ne!(
            K32GetProcessMemoryInfo(
                child.as_raw_handle(),
                (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                m.cb
            ),
            0
        );
        assert_ne!(
            GetProcessTimes(
                child.as_raw_handle(),
                &mut birth,
                &mut end,
                &mut kernel,
                &mut user
            ),
            0
        );
    }
    let ticks = |v: FILETIME| ((v.dwHighDateTime as u64) << 32) | v.dwLowDateTime as u64;
    (
        m.WorkingSetSize as f64 / 1048576.,
        m.PeakWorkingSetSize as f64 / 1048576.,
        (ticks(kernel) + ticks(user)) as f64 / 10000.,
    )
}
fn fixture(tmp: &Path, time: i64) {
    let folder = tmp.join("Local/CodexPinned-0.177.4/live-compact/usage-v1");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(tmp.join("home")).unwrap();
    let db = rusqlite::Connection::open(tmp.join("home/state_5.sqlite")).unwrap();
    db.execute_batch("create table threads(id text primary key,rollout_path text,created_at int,updated_at int,title text,source text,cwd text)").unwrap();
    let log = folder.join(format!("usage-{}-{}.jsonl", day(time), "a".repeat(32)));
    let mut writer = BufWriter::new(File::create(log).unwrap());
    for i in 0..ROWS {
        let model = "gpt-6.3-astra";
        let id = key("thread", &format!("session{}", i % 24));
        let turn = key("turn", &format!("turn{}", i / 12));
        let record = json!({"v":1,"at":time-((ROWS-i)as i64)*240,"client":"official","build":"0.177.4-c7",
     "thread":id,"turn":turn,"root":turn,"response":key("response",&format!("reply-{i}")),
     "role":"main","kind":"sample","model":model,"effort":"high","tier":"default","template":"v2","incomplete":false,
     "input":25000,"cached":24064,"write":0,"output":510,"reasoning":220,"total":25510,
     "cache":{"schema":1,"gapMs":5000,"expectedRead":23000,"previousItems":8,"matchedItems":8,"previousInput":24300,"change":"append"},
     "route":{"v":1,"requested":model,"header":if i%40==3{"gpt-6-luna"}else{model},"completed":true,
       "endStatus":"completed","firstEventMs":275,"firstTextMs":540+i%40,"elapsedMs":3400}});
        serde_json::to_writer(&mut writer, &record).unwrap();
        writer.write_all(b"\n").unwrap();
    }
}
fn rpc(
    child: &mut Child,
    reader: &mut BufReader<ChildStdout>,
    method: &str,
    params: Value,
) -> Value {
    let stream = child.stdin.as_mut().unwrap();
    writeln!(
        stream,
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
    )
    .unwrap();
    stream.flush().unwrap();
    let mut response = String::new();
    reader.read_line(&mut response).unwrap();
    let mut reply: Value = serde_json::from_str(&response).expect("本机服务没有正常应答");
    assert!(
        reply["error"].is_null() && reply["result"]["isError"] != true,
        "本机操作返回错误。"
    );
    reply["result"].take()
}
fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}
fn plugin(root: &Path, tmp: &Path, legacy: bool) -> Value {
    let app = root.join("desktop/resources/app");
    let mut cmd = if legacy {
        let mut c = child(&root.join("desktop/Codex Studio.exe"), tmp, true);
        c.arg(app.join("studio/server.cjs"));
        c
    } else {
        let mut c = child(&app.join("StudioRuntime.exe"), tmp, false);
        c.arg("mcp");
        c
    };
    let start = Instant::now();
    let mut process = cmd.spawn().unwrap();
    let mut io = BufReader::new(process.stdout.take().unwrap());
    rpc(
        &mut process,
        &mut io,
        "initialize",
        json!({"protocolVersion":"2025-11-25"}),
    );
    let tools = rpc(&mut process, &mut io, "tools/list", json!({}));
    assert!(tools["tools"].as_array().unwrap().len() >= 20);
    let ready = ms(start);
    thread::sleep(Duration::from_millis(85));
    let idle = measure(&process).0;
    let call = |name: &str, args: Value| json!({"name":name,"arguments":args});
    let nav_start = Instant::now();
    let model = rpc(
        &mut process,
        &mut io,
        "tools/call",
        call("studio_settings_read", json!({})),
    );
    let settings = ms(nav_start);
    let values = model["structuredContent"]["values"].as_object().unwrap();
    if legacy {
        assert_eq!(values.len(), 25);
    } else {
        // 新版按随本次构建发布的设置清单逐键核对，不能把旧版选项数量当作性能契约。
        let defaults = codex_studio_runtime::settings::PREFS["defaults"]
            .as_object()
            .unwrap();
        assert_eq!(values.len(), defaults.len());
        assert!(defaults.keys().all(|key| values.contains_key(key)));
    }
    let mut timings = vec![];
    for _ in 0..4 {
        let t = Instant::now();
        let d = rpc(
            &mut process,
            &mut io,
            "tools/call",
            call("studio_route_read", json!({"range":"24h","role":"all"})),
        );
        timings.push(ms(t));
        let all = &d["structuredContent"]["report"]["all"];
        assert_eq!(millis(&all["total"]), ROWS as i64);
        assert_eq!(millis(&all["lower"]), (ROWS / 40) as i64);
    }
    let mut reports = vec![];
    for _ in 0..3 {
        let t = Instant::now();
        let report = rpc(
            &mut process,
            &mut io,
            "tools/call",
            call(
                "studio_query",
                json!({"view":"usage","period":"week","detail":"requests"}),
            ),
        );
        reports.push(ms(t));
        assert_eq!(report["structuredContent"]["总计"]["请求"], ROWS);
        assert_eq!(
            report["structuredContent"]["records"]["items"]
                .as_array()
                .unwrap()
                .len(),
            16
        );
    }
    let first_route = timings[0];
    let first_usage = reports[0];
    timings.sort_by(f64::total_cmp);
    reports.sort_by(f64::total_cmp);
    thread::sleep(Duration::from_millis(160));
    let (working, peak, cpu) = measure(&process);
    drop(process.stdin.take());
    assert!(process.wait().unwrap().success());
    json!({"ready":ready,"idle":idle,"routeFirst":first_route,"usageFirst":first_usage,"settings":settings,"routes":(timings[1]+timings[2])*0.5,"usage":reports[1],"hot":working,"peak":peak,"cpu":cpu})
}
fn verify(root: &Path, gui: &Path, tmp: &Path, legacy: bool) -> Value {
    let mut cmd = child(&root.join("desktop/Codex Studio.exe"), tmp, legacy);
    if legacy {
        cmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/legacy-prepare.cjs"))
            .arg(root)
            .arg(gui);
    } else {
        cmd.args(["--official", "--verify-only"]);
    }
    let start = Instant::now();
    let mut task = cmd.spawn().unwrap();
    drop(task.stdin.take());
    let out = task.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        std::io::copy(&mut BufReader::new(out), &mut std::io::sink()).unwrap()
    });
    assert!(task.wait().unwrap().success(), "本机启动核验失败");
    let elapsed = ms(start);
    let (_, peak, cpu) = measure(&task);
    reader.join().unwrap();
    json!({"prepare":elapsed,"prepareCpu":cpu,"preparePeak":peak})
}
#[test]
#[ignore = "需要两份隔离装配，c7 可直接使用原版载荷。执行期间不打开 UI 或请求网络。"]
fn paired_offline() {
    let override_root = env::var_os("STUDIO_BENCH_PLUGIN").map(PathBuf::from);
    let old = base("LC_PREVIOUS_ROOT", "0.177.4-c7");
    let new = base("LC_RUN_ROOT", "0.177.4-c21");
    let dir = tempfile::tempdir().unwrap();
    let time = now();
    let rounds = env::var("STUDIO_BENCH_ROUNDS")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(5)
        .clamp(1, 13);
    println!("合成记录 {ROWS} 条，交替 {rounds} 轮；耗时毫秒，工作集 MiB。");
    for n in 0..rounds {
        for legacy in [n % 2 == 0, n % 2 != 0] {
            let root = if legacy { &old } else { &new };
            let tmp = dir.path().join(format!("p{n}-{legacy}"));
            fixture(&tmp, time);
            let runtime = if legacy {
                root
            } else {
                override_root.as_ref().unwrap_or(root)
            };
            let p = plugin(runtime, &tmp, legacy);
            let v = if override_root.is_none() {
                verify(root, &new.join("app"), &tmp, legacy)
            } else {
                Value::Null
            };
            println!(
                "本机基准 {}",
                json!({"round":n,"version":if legacy{"c7"}else if override_root.is_some(){"dev"}else{CURRENT},"plugin":p,"verify":v})
            );
        }
    }
}

// 对照同样的原始计量。简报只答概要问题，不能用它替代完整审计导出。
#[test]
#[ignore = "需要 c8 及本次安装版，只读相同的合成计数"]
fn summary_offline() {
    use std::io::Read;
    let old = base("STUDIO_C8_ROOT", "0.177.4-c8");
    let new = base("LC_RUN_ROOT", "0.177.4-c21");
    let fixture_dir = tempfile::tempdir().unwrap();
    let tmp = fixture_dir.path();
    fixture(tmp, now());
    let mut truth = None;
    let mut original_size = 0;
    for n in 0..5 {
        for pick in 0..3 {
            let operation = (n + pick) % 3;
            let version = ["c8", CURRENT, BRIEF][operation];
            let folder = if operation == 0 { &old } else { &new };
            let mut cmd = child(
                &folder.join("desktop/resources/app/StudioRuntime.exe"),
                tmp,
                false,
            );
            cmd.args(["usage", "--native", "--days", "2", "--json"]);
            if operation == 2 {
                cmd.arg("--brief");
            }
            let t = Instant::now();
            let mut task = cmd.spawn().unwrap();
            let mut body = Vec::new();
            task.stdout.take().unwrap().read_to_end(&mut body).unwrap();
            assert!(task.wait().unwrap().success());
            let elapsed = ms(t);
            let (_, peak, cpu) = measure(&task);
            let data: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(data["总计"]["请求"], ROWS);
            let counts = [
                "请求",
                "输入",
                "缓存读取",
                "未命中输入",
                "输出",
                "其中推理",
                "缓存命中率百分比",
            ]
            .map(|label| data["总计"][label].clone());
            assert_eq!(truth.get_or_insert_with(|| counts.clone()), &counts);
            match operation {
                0 => original_size = body.len(),
                1 => assert!(
                    body.len() <= original_size + 16384,
                    "不能在每个分组中重复附加空计数"
                ),
                _ => assert!(body.len() < 4096 && data["简报"] == true),
            }
            println!(
                "简报对照 {}",
                json!({"trial":n,"version":version,"bytes":body.len(),"ms":elapsed,"peakMiB":peak,"cpuMs":cpu})
            );
        }
    }
}
