//! 仅统计当前安装目录、当前 Windows 会话的程序。按进程身份差分 CPU，图表只保留本机数值。
use crate::{App, Res, V, digest, file_lock, flag, json, mkdir, normalized, now, read_json, save};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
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
    UI::WindowsAndMessaging::*,
};

const HOUR: i64 = 3_600_000;
const MAX_SAMPLES: usize = 361;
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
    pub approx: bool,
    pub hidden: bool,
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Snapshot {
    pub latest: Sample,
    pub timing: Timing,
    pub trend: Vec<(i64, u64, Option<f64>)>,
}

impl Snapshot {
    fn update(&mut self, measurement: Sample, clock: Timing) {
        let at = measurement.at;
        self.trend
            .retain(|row| row.0 > at.saturating_sub(HOUR) && row.0 <= at);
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
    let Ok(value) = read_json(location(ctx), 64 * 1024) else {
        return Snapshot::default();
    };
    let Ok(snapshot) = serde_json::from_value::<Snapshot>(value) else {
        return Snapshot::default();
    };
    let at = now();
    if snapshot.trend.len() > MAX_SAMPLES
        || snapshot.latest.at > at
        || snapshot.latest.at <= at.saturating_sub(HOUR)
        || snapshot.trend.iter().any(|row| {
            row.0 > at || row.1 > 1 << 54 || row.2.is_some_and(|cpu| !(0.0..=100.0).contains(&cpu))
        })
    {
        return Snapshot::default();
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
    let mut result = json!(snap);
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

#[derive(Clone, Copy)]
pub enum Mark {
    Frame,
    Connected,
    History(usize),
    Accepted,
    FirstText,
}
struct State {
    clock: Mutex<Timing>,
    snapshot: Mutex<Snapshot>,
    window: std::sync::OnceLock<Arc<std::sync::atomic::AtomicIsize>>,
    busy: AtomicBool,
    manual: Mutex<Option<Instant>>,
    enabled: AtomicBool,
}
pub struct Recorder {
    data: Arc<State>,
    wake: mpsc::SyncSender<()>,
}
impl Recorder {
    pub fn start(ctx: App, active: bool) -> Self {
        let data = Arc::new(State {
            clock: Mutex::new(Timing::default()),
            snapshot: Mutex::new(Snapshot::default()),
            window: std::sync::OnceLock::new(),
            busy: AtomicBool::new(true),
            manual: Mutex::new(None),
            enabled: AtomicBool::new(active),
        });
        let (wake, rx) = mpsc::sync_channel(1);
        let child = data.clone();
        let _ = thread::Builder::new()
            .name("studio-performance".into())
            .spawn(move || watch(ctx, child, rx));
        Self { data, wake }
    }
    pub fn snapshot(&self) -> Snapshot {
        self.data
            .snapshot
            .lock()
            .map(|v| v.clone())
            .unwrap_or_default()
    }
    pub fn refresh(&self) {
        let _ = self.wake.try_send(());
    }
    pub fn set_primary_window(&self, window: Arc<std::sync::atomic::AtomicIsize>) {
        let _ = self.data.window.set(window);
    }
    pub fn busy(&self, v: bool) {
        self.data.busy.store(v, Ordering::Relaxed)
    }
    pub fn mark(&self, which: Mark, elapsed: Duration) {
        if !self.data.enabled.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut a) = self.data.clock.lock() {
            let n = Some(elapsed.as_millis().min(MAX_DELAY as u128) as u64);
            match which {
                Mark::Frame => {
                    a.frame.get_or_insert(n.unwrap_or_default());
                }
                Mark::Connected => {
                    a.connected.get_or_insert(n.unwrap_or_default());
                }
                Mark::History(len) => {
                    a.history = n;
                    a.history_items = Some(len as u64)
                }
                Mark::Accepted => {
                    a.accepted = n;
                }
                Mark::FirstText => a.first_text = n,
            }
        }
    }
    pub fn saved(&self) {
        if self.data.enabled.load(Ordering::Relaxed)
            && let Ok(mut clock) = self.data.clock.lock()
        {
            clock.saved_calls = clock.saved_calls.saturating_add(1)
        }
    }
}

// 只跟踪窗口层绑定的本进程主窗口。IME、工具提示和其他辅助窗口不能冒充它。
fn hidden(data: &State) -> bool {
    let Some(window) = data.window.get() else {
        return false;
    };
    let raw = window.load(Ordering::Acquire);
    if raw == 0 {
        return false;
    }
    let hwnd = raw as HWND;
    unsafe {
        let mut owner = 0;
        if GetWindowThreadProcessId(hwnd, &mut owner) == 0 || owner != std::process::id() {
            return false;
        }
        if IsIconic(hwnd) == 0 && IsWindowVisible(hwnd) != 0 {
            return false;
        }
        let mut pid = 0;
        let front = GetForegroundWindow();
        if !front.is_null() && front != hwnd {
            GetWindowThreadProcessId(front, &mut pid);
            if pid == owner && IsWindowVisible(front) != 0 && IsIconic(front) == 0 {
                return false;
            }
        }
        true
    }
}
fn can_release(
    mode: &str,
    pressure: bool,
    idle: Duration,
    cooldown: Option<Duration>,
    busy: bool,
    manual: bool,
) -> bool {
    if busy {
        return false;
    }
    if manual {
        return idle >= Duration::from_secs(2);
    }
    if cooldown.is_some_and(|d| d < Duration::from_secs(15 * 60)) {
        return false;
    }
    let wait = match (mode, pressure) {
        (_, true) => 60,
        ("light", false) => 90,
        ("balanced", false) => 240,
        _ => return false,
    };
    idle >= Duration::from_secs(wait)
}
// 只允许当前进程自行整理；不传进程号，不清理正在工作的子进程。
fn trim(ctx: &App, data: &State, manual: bool) -> Option<u64> {
    let path = std::env::current_exe().ok()?;
    if normalized(&path) != normalized(&ctx.app().join("StudioDesktop.exe")) {
        return None;
    }
    let h = unsafe { GetCurrentProcess() };
    let before = mem(h)?.0;
    if before
        < (if manual {
            8 * 1024 * 1024
        } else {
            16 * 1024 * 1024
        })
        || !hidden(data)
        || data.busy.load(Ordering::Acquire)
    {
        return None;
    }
    let a = cpu_times(h)?.1;
    thread::sleep(Duration::from_millis(500));
    if cpu_times(h)?.1.saturating_sub(a) > 160000
        || !hidden(data)
        || data.busy.load(Ordering::Acquire)
    {
        return None;
    }
    if unsafe { K32EmptyWorkingSet(h) } == 0 {
        return None;
    }
    Some(before.saturating_sub(mem(h)?.0))
}
fn watch(ctx: App, data: Arc<State>, rx: mpsc::Receiver<()>) {
    let mut prior: Option<(Instant, Pids)> = None;
    let mut idle_since = None;
    let mut last_release = None;
    let mut history = Snapshot::default();
    let mut sleep = 1;
    let mut enabled = false;
    let mut wake_at = Instant::now();
    let mut active_requests = 0;
    let logical = thread::available_parallelism().map_or(1, |x| x.get());
    let mut lock = None;
    loop {
        match rx.recv_timeout(Duration::from_secs(sleep)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Ok(()) => {
                if wake_at.elapsed().as_millis() < 800 && active_requests > 0 {
                    continue;
                }
                wake_at = Instant::now();
                active_requests = 5;
            }
            _ => (),
        }
        sleep = 10;
        let Ok(cfg) = ctx.config() else { continue };
        let collect = flag(&cfg["performanceHistory"]);
        let saver = flag(&cfg["reduceIdleMemory"]);
        let path = location(&ctx);
        if enabled != collect {
            enabled = collect;
            data.enabled.store(collect, Ordering::Relaxed);
            if collect {
                history = stored(&ctx)
            } else {
                history = Snapshot::default();
                prior = None;
                if let Ok(mut snap) = data.snapshot.lock() {
                    *snap = Snapshot::default()
                }
                if let Ok(mut clock) = data.clock.lock() {
                    *clock = Timing::default()
                }
                lock = None;
            }
        }
        if !collect && !saver {
            sleep = 25;
            continue;
        }
        let hidden = hidden(&data);
        let busy = data.busy.load(Ordering::Acquire);
        if !hidden || busy {
            idle_since = None;
        } else {
            idle_since.get_or_insert_with(Instant::now);
        }
        if hidden {
            sleep = 30
        }
        if active_requests > 0 && !hidden {
            active_requests -= 1;
            sleep = 3;
        }
        if let Some(since) = idle_since
            && saver
        {
            let mut ms = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            let pressure = unsafe { GlobalMemoryStatusEx(&mut ms) != 0 }
                && ms.ullAvailPhys < (ms.ullTotalPhys / 8).min(3 << 30);
            let manual = data
                .manual
                .lock()
                .ok()
                .and_then(|g| *g)
                .is_some_and(|at| at.elapsed() < Duration::from_secs(300));
            if can_release(
                crate::string(&cfg["performanceMode"]),
                pressure,
                since.elapsed(),
                last_release.map(|a: Instant| a.elapsed()),
                busy,
                manual,
            ) {
                if let Some(bytes) = trim(&ctx, &data, manual) {
                    last_release = Some(Instant::now());
                    if let Ok(mut g) = data.manual.lock() {
                        *g = None;
                    }
                    if let Ok(mut clock) = data.clock.lock() {
                        clock.trimmed_at = Some(now());
                        clock.released = Some(bytes);
                    }
                }
            } else if manual {
                sleep = 3
            }
        }
        if !collect {
            continue;
        }
        if let Some((mut reading, ids)) = measure(&ctx.root, hidden) {
            if let Some((start, old)) = prior.take() {
                reading.cpu = percent(&old, &ids, start.elapsed(), logical)
            }
            prior = Some((Instant::now(), ids));
            let clock = data.clock.lock().map(|g| *g).unwrap_or_default();
            history.update(reading, clock);
            if let Ok(mut slot) = data.snapshot.lock() {
                *slot = history.clone()
            }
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
impl Recorder {
    pub fn release_when_hidden(&self) {
        if let Ok(mut mark) = self.data.manual.lock() {
            *mark = Some(Instant::now());
        }
        self.refresh();
    }
    pub fn restart_timer(&self) {
        if let Ok(mut clock) = self.data.clock.lock() {
            clock.first_text = None;
            clock.accepted = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
    fn idle_safety() {
        let sec = Duration::from_secs;
        assert!(!can_release(
            "balanced",
            false,
            sec(120),
            None,
            false,
            false
        ));
        assert!(can_release("light", false, sec(90), None, false, false));
        assert!(!can_release(
            "light",
            true,
            sec(420),
            Some(sec(40)),
            false,
            false
        ));
        assert!(!can_release("light", true, sec(420), None, true, true));
        assert!(can_release("full", true, sec(90), None, false, false));
        assert!(!can_release("full", false, sec(3600), None, false, false));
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
