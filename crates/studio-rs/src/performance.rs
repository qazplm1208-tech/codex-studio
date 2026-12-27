//! 仅统计当前安装目录、当前 Windows 会话的程序。按进程身份差分 CPU，图表只保留本机数值。
use crate::{App, Res, V, digest, file_lock, flag, json, mkdir, normalized, now, read_json, save};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    mem::size_of,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{
        Diagnostics::ToolHelp::*, ProcessStatus::*, RemoteDesktop::ProcessIdToSessionId,
        SystemInformation::*, Threading::*,
    },
};

const HOUR: i64 = 3_600_000;
const MAX_SAMPLES: usize = 361;
const MIN_GAP: Duration = Duration::from_millis(800);
const MAX_PEAKS: usize = HOUR as usize / 800 + 2;
const MAX_DELAY: u64 = 3_600_000;
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Timing {
    pub frame: Option<u64>,
    pub connected: Option<u64>,
    pub history: Option<u64>,
    pub accepted: Option<u64>,
    pub first_text: Option<u64>,
    pub history_items: Option<u64>,
    pub saved_calls: u64,
    pub trimmed_at: Option<i64>,
    pub released: Option<u64>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Usage {
    pub count: u32,
    pub private: u64,
    pub committed: u64,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sample {
    pub at: i64,
    pub rust: Usage,
    pub official: Usage,
    pub engine: Usage,
    pub tools: Usage,
    pub services: Usage,
    pub total: Usage,
    pub physical: u64,
    pub available: u64,
    pub cpu: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_reason: Option<String>,
    pub approx: bool,
    pub hidden: bool,
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Snapshot {
    pub latest: Sample,
    pub timing: Timing,
    pub trend: Vec<(i64, u64, Option<f64>)>,
    // 只保存仍可能成为未来一小时峰值的样本。旧版本文件没有此字段。
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    peaks: VecDeque<(i64, u64)>,
}

impl Snapshot {
    fn record_peak(&mut self, at: i64, bytes: u64) {
        while self
            .peaks
            .back()
            .is_some_and(|&(t, n)| t > at || n <= bytes)
        {
            self.peaks.pop_back();
        }
        while self.peaks.len() >= MAX_PEAKS {
            self.peaks.pop_front();
        }
        self.peaks.push_back((at, bytes));
    }
    fn expire(&mut self, at: i64) {
        let cutoff = at.saturating_sub(HOUR);
        self.trend.retain(|row| row.0 > cutoff && row.0 <= at);
        while self.peaks.front().is_some_and(|&(t, _)| t <= cutoff) {
            self.peaks.pop_front();
        }
        while self.peaks.back().is_some_and(|&(t, _)| t > at) {
            self.peaks.pop_back();
        }
    }
    fn update(&mut self, measurement: Sample, clock: Timing) {
        let at = measurement.at;
        self.expire(at);
        self.record_peak(at, measurement.total.private);
        if self
            .trend
            .last()
            .is_some_and(|row| at.div_euclid(10000) == row.0.div_euclid(10000))
        {
            self.trend.pop();
        }
        while self.trend.len() >= MAX_SAMPLES {
            self.trend.remove(0);
        }
        self.trend
            .push((at, measurement.total.private, measurement.cpu));
        self.latest = measurement;
        self.timing = clock;
    }
}
fn location(ctx: &App) -> PathBuf {
    ctx.store
        .join("performance-v1")
        .join(format!("{}.json", &digest(normalized(&ctx.root))[..16]))
}
fn stored(ctx: &App) -> Snapshot {
    let Ok(value) = read_json(location(ctx), 256 * 1024) else {
        return Snapshot::default();
    };
    let Ok(mut snapshot) = serde_json::from_value::<Snapshot>(value) else {
        return Snapshot::default();
    };
    let at = now();
    if snapshot.trend.len() > MAX_SAMPLES
        || snapshot.peaks.len() > MAX_PEAKS
        || snapshot.latest.total.private > 1 << 54
        || snapshot
            .peaks
            .iter()
            .any(|&(t, n)| t > snapshot.latest.at || n > 1 << 54)
        || snapshot
            .peaks
            .iter()
            .zip(snapshot.peaks.iter().skip(1))
            .any(|(a, b)| a.0 > b.0 || a.1 <= b.1)
        || snapshot.latest.at > at
        || snapshot.latest.at <= at.saturating_sub(HOUR)
        || snapshot.trend.iter().any(|row| {
            row.0 > at || row.1 > 1 << 54 || row.2.is_some_and(|cpu| !(0.0..=100.0).contains(&cpu))
        })
    {
        return Snapshot::default();
    }
    snapshot.expire(at);
    if snapshot.peaks.is_empty() {
        for (t, n, _) in snapshot.trend.clone() {
            snapshot.record_peak(t, n);
        }
        snapshot.record_peak(snapshot.latest.at, snapshot.latest.total.private);
    }
    snapshot
}
pub fn read(ctx: &App) -> Res<V> {
    let cfg = ctx.config()?;
    if !flag(&cfg["performanceHistory"]) {
        return Ok(json!({"enabled":false}));
    }
    let snap = stored(ctx);
    if snap.latest.at == 0 {
        return Ok(json!({"enabled":true,"missing":true}));
    }
    let mut result = json!({"latest":snap.latest,"timing":snap.timing,"trend":snap.trend});
    if let Some(&(at, bytes)) = snap.peaks.front() {
        result["peakPrivate"] = json!(bytes);
        result["peakAt"] = json!(at);
    }
    result["enabled"] = json!(true);
    result["stale"] = json!(now().saturating_sub(snap.latest.at) > 75_000);
    Ok(result)
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn image(handle: HANDLE) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut buffer = [0u16; 1024];
    let mut n = buffer.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut n) } == 0 {
        return None;
    }
    Some(std::ffi::OsString::from_wide(&buffer[..n as usize]).into())
}
fn cpu_times(handle: HANDLE) -> Option<(u64, u64)> {
    let mut t = [FILETIME::default(); 4];
    if unsafe { GetProcessTimes(handle, &mut t[0], &mut t[1], &mut t[2], &mut t[3]) } == 0 {
        return None;
    }
    let num = |f: FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
    Some((num(t[0]), num(t[2]).saturating_add(num(t[3]))))
}
fn mem(handle: HANDLE) -> Option<(u64, u64, bool)> {
    let mut m = PROCESS_MEMORY_COUNTERS_EX2::default();
    let ptr = std::ptr::addr_of_mut!(m).cast::<PROCESS_MEMORY_COUNTERS>();
    m.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    let known = unsafe { K32GetProcessMemoryInfo(handle, ptr, m.cb) } != 0;
    if !known {
        m.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        if unsafe { K32GetProcessMemoryInfo(handle, ptr, m.cb) } == 0 {
            return None;
        }
    }
    Some((
        if known {
            m.PrivateWorkingSetSize
        } else {
            m.WorkingSetSize
        } as u64,
        m.PrivateUsage as u64,
        !known,
    ))
}
fn add(u: &mut Usage, value: (u64, u64, bool)) {
    u.count += 1;
    u.private = u.private.saturating_add(value.0);
    u.committed = u.committed.saturating_add(value.1);
}
fn role(name: &str) -> Option<usize> {
    match name {
        "studiodesktop.exe" => Some(0),
        "chatgpt.exe" | "skydive.exe" => Some(1),
        "codex-studio-native.exe" | "codex-studio-app-server.exe" => Some(2),
        "codex.exe"
        | "node_repl.exe"
        | "codex-code-mode-host.exe"
        | "codex-computer-use-swift.exe"
        | "codex-command-runner.exe"
        | "studio-transcribe.exe"
        | "studio-dictation-stream.exe" => Some(3),
        "studioruntime.exe"
        | "studioarchive.exe"
        | "codex studio.exe"
        | "studiovoice.exe"
        | "officialdesktop.exe" => Some(4),
        _ => None,
    }
}
type Pids = HashMap<(u32, u64), u64>;
fn percent(then: &Pids, now: &Pids, elapsed: Duration, logical: usize) -> Option<f64> {
    if then.is_empty() || logical == 0 || elapsed.as_millis() < 100 {
        return None;
    }
    let mut ticks = 0u64;
    let mut matching = false;
    for (key, n) in now {
        if let Some(prev) = then.get(key) {
            ticks = ticks.saturating_add(n.saturating_sub(*prev));
            matching = true;
        }
    }
    let fraction = ticks as f64 / 10_000_000.0 / elapsed.as_secs_f64() / logical as f64;
    matching.then_some((fraction.clamp(0., 1.) * 100_000.).round() / 1000.)
}

fn measure(root: &Path, hidden: bool) -> Option<(Sample, Pids)> {
    let prefix = normalized(root) + "\\";
    let mut snap = Sample {
        at: now(),
        hidden,
        ..Default::default()
    };
    let mut ids = Pids::new();
    unsafe {
        let mut system = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut system) != 0 {
            snap.physical = system.ullTotalPhys;
            snap.available = system.ullAvailPhys
        }
        let mut sid = 0;
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut sid) == 0 {
            return None;
        }
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return None;
        }
        let list = Handle(raw);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(list.0, &mut entry);
        while next != 0 {
            let n = entry
                .szExeFile
                .iter()
                .position(|i| *i == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..n]).to_ascii_lowercase();
            let id = entry.th32ProcessID;
            next = Process32NextW(list.0, &mut entry);
            let Some(kind) = role(&name) else { continue };
            let mut child_session = 0;
            if ProcessIdToSessionId(id, &mut child_session) == 0 || child_session != sid {
                continue;
            }
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
            if h.is_null() {
                continue;
            }
            let h = Handle(h);
            if image(h.0).is_none_or(|path| !normalized(&path).starts_with(&prefix)) {
                continue;
            }
            let Some(value) = mem(h.0) else { continue };
            if let Some((born, time)) = cpu_times(h.0) {
                ids.insert((id, born), time);
            }
            let bucket = match kind {
                0 => &mut snap.rust,
                1 => &mut snap.official,
                2 => &mut snap.engine,
                3 => &mut snap.tools,
                _ => &mut snap.services,
            };
            add(bucket, value);
            add(&mut snap.total, value);
            snap.approx |= value.2;
        }
    }
    (snap.total.count > 0).then_some((snap, ids))
}

// 侧栏只报告当前官方页面是否可见以及首次挂载时间，不读取聊天、提示词、账号或网页内容。
struct State {
    clock: Mutex<Timing>,
    hidden: AtomicBool,
    enabled: AtomicBool,
}
pub struct Recorder {
    data: Arc<State>,
    wake: mpsc::SyncSender<()>,
}
impl Recorder {
    pub fn start(ctx: App, active: bool, elapsed: Duration) -> Self {
        let timing = Timing {
            frame: active.then_some(elapsed.as_millis().min(MAX_DELAY as u128) as u64),
            ..Timing::default()
        };
        let data = Arc::new(State {
            clock: Mutex::new(timing),
            hidden: AtomicBool::new(false),
            enabled: AtomicBool::new(active),
        });
        let (wake, rx) = mpsc::sync_channel(1);
        let child = data.clone();
        let _ = thread::Builder::new()
            .name("studio-performance".into())
            .spawn(move || watch(ctx, child, rx));
        Self { data, wake }
    }
    pub fn refresh(&self) {
        let _ = self.wake.try_send(());
    }
    pub fn visibility(&self, hidden: bool) {
        if self.data.hidden.swap(hidden, Ordering::AcqRel) != hidden {
            self.refresh()
        }
    }
}
fn watch(ctx: App, data: Arc<State>, rx: mpsc::Receiver<()>) {
    let mut prior: Option<(Instant, Pids)> = None;
    let mut history = Snapshot::default();
    let mut sleep = 1;
    let mut enabled = false;
    let mut active_requests = 0;
    let logical = thread::available_parallelism().map_or(1, |x| x.get());
    let mut lock = None;
    loop {
        match rx.recv_timeout(Duration::from_secs(sleep)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Ok(()) => {
                // 页面刷新和自动计时可能同时抵达。按上一次真实采样的时间合并，不能重置 CPU 基线。
                active_requests = 5;
                if prior
                    .as_ref()
                    .is_some_and(|(when, _)| when.elapsed() < MIN_GAP)
                {
                    sleep = if data.hidden.load(Ordering::Acquire) {
                        40
                    } else {
                        3
                    };
                    continue;
                }
            }
            _ => (),
        }
        sleep = 10;
        let Ok(cfg) = ctx.config() else { continue };
        let collect = flag(&cfg["performanceHistory"]);
        let path = location(&ctx);
        if enabled != collect {
            enabled = collect;
            data.enabled.store(collect, Ordering::Relaxed);
            if collect {
                history = stored(&ctx)
            } else {
                history = Snapshot::default();
                prior = None;
                if let Ok(mut clock) = data.clock.lock() {
                    *clock = Timing::default()
                }
                lock = None;
            }
        }
        if !collect {
            sleep = 35;
            continue;
        }
        let hidden = data.hidden.load(Ordering::Acquire);
        if hidden {
            sleep = 40;
            active_requests = 0;
        } else if active_requests > 0 {
            active_requests -= 1;
            sleep = 3;
        }
        if let Some((mut reading, ids)) = measure(&ctx.root, hidden) {
            reading.cpu_reason = if let Some((start, old)) = prior.take() {
                reading.cpu = percent(&old, &ids, start.elapsed(), logical);
                reading.cpu.is_none().then(|| "没有可配对的进程样本".into())
            } else {
                Some("等待第二个样本".into())
            };
            prior = Some((Instant::now(), ids));
            let clock = data.clock.lock().map(|g| *g).unwrap_or_default();
            history.update(reading, clock);
            if lock.is_none()
                && let Some(dir) = path.parent()
                && mkdir(dir).is_ok()
            {
                lock = file_lock(&path.with_extension("lock")).ok();
            }
            if lock.is_some() {
                let _ = save(&path, &json!(history));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn reading(at: i64, bytes: u64) -> Sample {
        Sample {
            at,
            total: Usage {
                private: bytes,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    #[test]
    fn same_bucket_retains_the_real_peak_until_each_sample_expires() {
        let mut p = Snapshot::default();
        let t = 1_800_000_040_000;
        for (delta, bytes) in [(1000, 9612), (4000, 9154), (7000, 9511), (10000, 9100)] {
            p.update(reading(t + delta, bytes), Timing::default());
        }
        assert_eq!(p.trend.len(), 2);
        assert_eq!(p.latest.total.private, 9100);
        assert_eq!(p.peaks.front(), Some(&(t + 1000, 9612)));
        let mut restored: Snapshot = serde_json::from_value(json!(p)).unwrap();
        restored.expire(t + HOUR + 999);
        assert_eq!(restored.peaks.front(), Some(&(t + 1000, 9612)));
        restored.expire(t + HOUR + 1000);
        assert_eq!(restored.peaks.front(), Some(&(t + 7000, 9511)));
        restored.expire(t + HOUR + 7000);
        assert_eq!(restored.peaks.front(), Some(&(t + 10000, 9100)));
        restored.expire(t + HOUR + 10000);
        assert!(restored.peaks.is_empty());
    }

    #[test]
    fn sampled_peak_matches_every_raw_window_and_restores_legacy_points() {
        let mut p = Snapshot::default();
        let start = now() - 2 * HOUR;
        let mut all = VecDeque::new();
        for n in 0..9000_i64 {
            let t = start + 800 * n;
            let bytes = (((n * 881 + 3) % 1099) * 4096) as u64;
            p.update(reading(t, bytes), Timing::default());
            all.push_back((t, bytes));
            while all.front().unwrap().0 <= t - HOUR {
                all.pop_front();
            }
            assert_eq!(
                p.peaks.front().unwrap().1,
                all.iter().map(|v| v.1).max().unwrap()
            );
        }
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let ctx = App {
            root: root.clone(),
            home: root.clone(),
            sqlite: root.clone(),
            store: root.clone(),
            local: root,
        };
        std::fs::write(ctx.prefs(), br#"{"performanceHistory":true}"#).unwrap();
        let mut legacy = json!(p);
        legacy.as_object_mut().unwrap().remove("peaks");
        save(location(&ctx), &legacy).unwrap();
        let view = read(&ctx).unwrap();
        assert!(
            view["peakPrivate"]
                .as_u64()
                .is_some_and(|n| n >= p.latest.total.private)
        );
        assert!(view.get("peaks").is_none());
    }

    #[test]
    fn peak_storage_stays_bounded_when_every_sample_is_smaller() {
        let mut p = Snapshot::default();
        for n in 0..4800 {
            p.update(
                reading(1_800_000_040_000 + 800 * n, (1u64 << 54) - n as u64),
                Timing::default(),
            );
        }
        assert!(p.peaks.len() <= MAX_PEAKS);
        assert!(serde_json::to_vec(&p).unwrap().len() < 256 * 1024);
    }
    #[test]
    fn lifetimes_are_not_spliced() {
        let a = HashMap::from([((1, 8), 10), ((2, 3), 11)]);
        let b = HashMap::from([((1, 8), 10_000_010), ((2, 4), 25_000_000)]);
        assert_eq!(percent(&a, &b, Duration::from_secs(2), 4), Some(12.5));
        assert_eq!(
            percent(&a, &HashMap::new(), Duration::from_secs(2), 4),
            None
        );
        assert_eq!(percent(&a, &b, Duration::ZERO, 4), None);
    }
    #[test]
    #[ignore = "只使用 LC_RUNTIME_EXE 明确指定的测试组件及新建临时目录，实测 Windows CPU 配对和内存峰值。"]
    fn actual_process_sampling_survives_nearby_wakes() {
        use std::{fs, io::Write, process::Stdio};
        let supplied =
            PathBuf::from(std::env::var_os("LC_RUNTIME_EXE").expect("请指定隔离运行时。"));
        assert!(supplied.ends_with("desktop/resources/app/StudioRuntime.exe"));
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let ctx = App {
            root: root.clone(),
            store: root.join("store"),
            home: root.join("home"),
            sqlite: root.join("home"),
            local: root.clone(),
        };
        let exe = ctx.app().join("StudioRuntime.exe");
        for p in [ctx.app(), ctx.home.clone(), ctx.store.clone()] {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(
            ctx.prefs(),
            br#"{"performanceHistory":true,"autoProbe":false,"routeMonitor":false}"#,
        )
        .unwrap();
        fs::copy(supplied, &exe).unwrap();
        let launch = || {
            let mut cmd = crate::command(&exe);
            cmd.env_clear();
            for key in ["SystemRoot", "WINDIR", "ComSpec", "SystemDrive"] {
                if let Some(v) = std::env::var_os(key) {
                    cmd.env(key, v);
                }
            }
            for key in [
                "USERPROFILE",
                "HOME",
                "APPDATA",
                "LOCALAPPDATA",
                "TEMP",
                "TMP",
                "CODEX_HOME",
                "CODEX_SQLITE_HOME",
            ] {
                cmd.env(key, &ctx.home);
            }
            let mut process = cmd
                .arg("mcp")
                .current_dir(&ctx.root)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            process
                .stdin
                .as_mut()
                .unwrap()
                .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"ping\",\"id\":1}\n")
                .unwrap();
            process
        };
        let mut a = launch();
        let mut b = launch();
        let record = Recorder::start(ctx.clone(), true, Duration::from_millis(100));
        let newer = |last: i64| {
            let begin = Instant::now();
            loop {
                let v = read(&ctx).unwrap();
                if v["latest"]["at"].as_i64().is_some_and(|at| at > last) {
                    break v;
                }
                assert!(
                    begin.elapsed() < Duration::from_secs(7),
                    "没有收到新的真实进程样本。"
                );
                thread::sleep(Duration::from_millis(20));
            }
        };
        let first = newer(0);
        assert_eq!(first["latest"]["total"]["count"], 2);
        let at = |v: &V| v["latest"]["at"].as_i64().unwrap();
        let peak = first["peakPrivate"].as_u64().unwrap();
        drop(b.stdin.take());
        assert!(b.wait().unwrap().success());
        thread::sleep(Duration::from_millis(900));
        record.refresh();
        let mut last = first;
        for _ in 0..4 {
            let current = newer(at(&last));
            assert_eq!(current["latest"]["total"]["count"], 1);
            assert!(current["latest"]["cpu"].is_number());
            assert!(current["latest"]["total"]["private"].as_u64().unwrap() < peak);
            assert_eq!(current["peakPrivate"], peak);
            record.refresh();
            thread::sleep(Duration::from_millis(150));
            let nearby = read(&ctx).unwrap();
            assert_eq!(at(&nearby), at(&current), "近同时到达的刷新不应重新采样。");
            assert!(nearby["latest"]["cpu"].is_number());
            println!(
                "真实采样 {}",
                json!({"at":at(&current),"cpu":current["latest"]["cpu"],"private":current["latest"]["total"]["private"],"peakPrivate":current["peakPrivate"],"peakAt":current["peakAt"]})
            );
            last = current;
        }
        drop(record);
        drop(a.stdin.take());
        assert!(a.wait().unwrap().success());
    }
    #[test]
    fn performance_off_does_not_read_previous_snapshots() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().to_owned();
        let app = App {
            root: p.clone(),
            store: p.clone(),
            home: p.clone(),
            sqlite: p.clone(),
            local: p.clone(),
        };
        std::fs::write(app.prefs(), br#"{"performanceHistory":false}"#).unwrap();
        assert_eq!(read(&app).unwrap(), json!({"enabled":false}));
        assert!(!location(&app).exists())
    }
    #[test]
    fn rapid_readings_keep_distinct_time_buckets() {
        let mut p = Snapshot::default();
        for n in 0..=20 {
            p.update(
                Sample {
                    at: n * 3000,
                    ..Default::default()
                },
                Timing::default(),
            );
        }
        assert_eq!(p.trend.len(), 7);
        assert_eq!(p.trend.last().unwrap().0, 60_000);
    }

    #[test]
    fn bounded_values() {
        let mut p = Snapshot::default();
        for n in 1..1800 {
            p.update(
                Sample {
                    at: n * 6000,
                    ..Default::default()
                },
                Timing::default(),
            );
        }
        assert!(p.trend.len() <= MAX_SAMPLES);
        assert!(p.trend.first().unwrap().0 > p.latest.at - HOUR);
        assert!(serde_json::to_vec(&p).unwrap().len() < 65536);
        p.update(
            Sample {
                at: 1,
                ..Default::default()
            },
            Timing::default(),
        );
        assert_eq!(p.trend.len(), 1);
    }
}
