//! 只允许本安装、同会话、隐藏且空闲的渲染子进程。没有外部进程号或任意路径参数。
use crate::{App, Res, V, flag, json, millis, monitor, normalized, now, ordinary, plain};
use serde::Deserialize;
use std::{
    collections::HashMap,
    mem::size_of,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{
        Diagnostics::ToolHelp::*, ProcessStatus::*, RemoteDesktop::ProcessIdToSessionId,
        SystemInformation::*, Threading::*,
    },
    UI::WindowsAndMessaging::*,
};
type ItemMap = HashMap<u32, Item>;
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn process(pid: u32, rights: u32) -> Option<Handle> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | rights, 0, pid) };
    (!h.is_null()).then(|| Handle(h))
}
fn path(h: &Handle) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let mut n = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut n) } == 0 {
        return None;
    }
    use std::os::windows::ffi::OsStringExt;
    Some(std::ffi::OsString::from_wide(&buf[..n as usize]).into())
}
pub fn running(dir: &Path) -> bool {
    let prefix = normalized(dir) + "\\";
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return true;
        }
        let snap = Handle(raw);
        let mut row = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap.0, &mut row) == 0 {
            return true;
        }
        loop {
            let end = row
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(row.szExeFile.len());
            let name = String::from_utf16_lossy(&row.szExeFile[..end]).to_ascii_lowercase();
            if matches!(name.as_str(), "chatgpt.exe" | "skydive.exe" | "codex.exe")
                && let Some(handle) = process(row.th32ProcessID, 0)
                && path(&handle).is_some_and(|file| normalized(&file).starts_with(&prefix))
            {
                return true;
            }
            if Process32NextW(snap.0, &mut row) == 0 {
                break;
            }
        }
    }
    false
}
fn pressure() -> bool {
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        GlobalMemoryStatusEx(&mut mem) != 0
            && mem.ullTotalPhys > 0
            && mem.ullAvailPhys < (mem.ullTotalPhys / 8).min(3 * 1024 * 1024 * 1024)
    }
}
fn quiet(ctx: &App, at: i64) -> bool {
    let Ok(latest) = std::fs::read_dir(ctx.live().join("usage-v1")) else {
        return false;
    };
    let mut seen = false;
    for f in latest {
        let Ok(entry) = f else { return false };
        let p = entry.path();
        if p.extension().is_none_or(|e| e != "jsonl") {
            continue;
        }
        if !plain(&p) {
            return false;
        }
        let Ok(t) = entry.metadata().and_then(|m| m.modified()) else {
            return false;
        };
        if t.duration_since(SystemTime::UNIX_EPOCH)
            .map_or(true, |n| n.as_millis() as i64 > at - 300000)
        {
            return false;
        }
        seen = true;
    }
    seen
}
#[derive(Deserialize)]
struct Item {
    #[serde(rename = "ProcessId")]
    pid: u32,
    #[serde(rename = "ParentProcessId")]
    parent: u32,
    #[serde(rename = "ExecutablePath")]
    image: Option<String>,
    #[serde(rename = "CommandLine")]
    line: Option<String>,
}
impl Item {
    fn main(&self) -> bool {
        self.line.as_deref().is_some_and(|s| !s.contains("--type="))
    }
    fn renderer(&self) -> bool {
        self.line
            .as_deref()
            .is_some_and(|s| s.split_whitespace().any(|w| w == "--type=renderer"))
    }
}
fn own(image: &Path) -> Res<ItemMap> {
    let mut sid = 0;
    unsafe {
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut sid) == 0 {
            return Err("无法确认本次桌面会话。".into());
        }
    }
    let c = wmi::WMIConnection::new().map_err(|_| "无法连接 Windows 状态服务。")?;
    let query = format!(
        "SELECT ProcessId, ParentProcessId, CommandLine, ExecutablePath FROM Win32_Process WHERE Name='ChatGPT.exe' AND SessionId={sid}"
    );
    let entries: Vec<Item> = c.raw_query(query).map_err(|_| "无法核对窗口所属位置。")?;
    let expected = normalized(image);
    Ok(entries
        .into_iter()
        .filter(|x| {
            x.image
                .as_deref()
                .is_some_and(|s| normalized(Path::new(s)) == expected)
        })
        .map(|v| (v.pid, v))
        .collect())
}
struct Windows<'a> {
    processes: &'a ItemMap,
    seen: bool,
    active: bool,
}
unsafe extern "system" fn visit(h: HWND, v: LPARAM) -> i32 {
    // 枚举回调同步完成，引用只在 EnumWindows 返回前有效。
    let state = unsafe { &mut *(v as *mut Windows<'_>) };
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(h, &mut pid);
        if let Some(x) = state.processes.get(&pid) {
            state.seen |= x.main();
            state.active |= IsWindowVisible(h) != 0 && IsIconic(h) == 0;
        }
    }
    1
}
fn hidden(all: &ItemMap) -> bool {
    let mut s = Windows {
        processes: all,
        seen: false,
        active: false,
    };
    unsafe {
        let mut fg = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut fg);
        if all.contains_key(&fg) {
            return false;
        }
        EnumWindows(Some(visit), &mut s as *mut _ as isize) != 0 && s.seen && !s.active
    }
}
fn timing(h: &Handle) -> Option<(u64, u64)> {
    let (mut create, mut end, mut user, mut kernel) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let mut code = 0;
    unsafe {
        if GetExitCodeProcess(h.0, &mut code) == 0
            || code != 259
            || GetProcessTimes(h.0, &mut create, &mut end, &mut kernel, &mut user) == 0
        {
            return None;
        }
    }
    let n = |v: FILETIME| u64::from(v.dwLowDateTime) + (u64::from(v.dwHighDateTime) << 32);
    Some((n(create), n(user) + n(kernel)))
}
fn size(h: &Handle) -> Option<usize> {
    let mut m = PROCESS_MEMORY_COUNTERS::default();
    let n = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    unsafe {
        if K32GetProcessMemoryInfo(h.0, &mut m, n) == 0 {
            return None;
        }
    }
    Some(m.WorkingSetSize)
}
fn eligible(all: &ItemMap, item: &Item) -> bool {
    item.renderer() && all.get(&item.parent).is_some_and(Item::main)
}
fn observe(ctx: &App, apply: bool) -> Res<V> {
    let image = ctx.root.join("app/ChatGPT.exe");
    if !ordinary(&ctx.root.join("app")) || !plain(&image) || !pressure() || !quiet(ctx, now()) {
        return Ok(json!({"state":"busy"}));
    }
    let all = own(&image)?;
    if !hidden(&all) {
        return Ok(json!({"state":"visible"}));
    }
    let threshold = 160 * 1024 * 1024;
    let mut candidates = vec![];
    for x in all.values().filter(|x| eligible(&all, x)) {
        let Some(h) = process(x.pid, 0) else { continue };
        if path(&h).is_none_or(|v| normalized(&v) != normalized(&image)) {
            continue;
        }
        let Some((born, cpu)) = timing(&h) else {
            continue;
        };
        let Some(bytes) = size(&h) else { continue };
        let age = now() - (born / 10000) as i64 + 11644473600000_i64;
        if age >= 300000 && bytes >= threshold {
            candidates.push((bytes, x.pid, x.parent, born, cpu))
        }
    }
    if candidates.is_empty() {
        return Ok(json!({"state":"small"}));
    }
    if !apply {
        return Ok(json!({"state":"hidden"}));
    }
    candidates.sort_unstable_by_key(|c| std::cmp::Reverse(c.0));
    thread::sleep(Duration::from_millis(650));
    let verified = own(&image)?;
    let (mut trimmed, mut before, mut after) = (0, 0, 0);
    for (_, pid, parent, born, cpu) in candidates {
        if trimmed == 2 || !pressure() || !quiet(ctx, now()) || !hidden(&verified) {
            break;
        }
        let Some(item) = verified.get(&pid) else {
            continue;
        };
        if item.parent != parent || !eligible(&verified, item) {
            continue;
        }
        let Some(h) = process(pid, PROCESS_SET_QUOTA) else {
            continue;
        };
        if path(&h).is_none_or(|v| normalized(&v) != normalized(&image)) {
            continue;
        }
        let Some((b, c)) = timing(&h) else { continue };
        let Some(ws) = size(&h) else { continue };
        if b != born
            || !(cpu..=cpu.saturating_add(160000)).contains(&c)
            || ws < threshold
            || !hidden(&verified)
        {
            continue;
        }
        let cfg = ctx.config()?;
        if !enabled(&cfg) {
            break;
        }
        if unsafe { K32EmptyWorkingSet(h.0) } == 0 {
            continue;
        }
        trimmed += 1;
        before += ws;
        after += size(&h).unwrap_or(ws);
    }
    Ok(
        json!({"state":if trimmed==0{"busy"}else{"trimmed"},"trimmed":trimmed,"before":before,"after":after}),
    )
}
fn enabled(s: &V) -> bool {
    flag(&s["reduceIdleMemory"]) && flag(&s["usageStats"])
}
pub fn plan(previous: &V, at: i64) -> Option<bool> {
    let t = millis(&previous["at"]);
    let age = at.saturating_sub(t);
    let delay = match string_or(previous) {
        "hidden" => 300000,
        "trimmed" => 2700000,
        _ => 600000,
    };
    if t > 0 && age >= 0 && age < delay {
        return None;
    }
    Some(t > 0 && string_or(previous) == "hidden" && (300000..=420000).contains(&age))
}
fn string_or(s: &V) -> &str {
    s["state"].as_str().unwrap_or("")
}
pub fn tick(ctx: &App, seen: &mut bool) -> Res<()> {
    let time = now();
    if !pressure() || !enabled(&ctx.config()?) || !quiet(ctx, time) {
        *seen = false;
        return Ok(());
    }
    let tag = crate::id();
    let mut apply = false;
    let claimed = monitor::replace_mark(ctx, "memoryState", |prior| {
        if millis(&prior["until"]) > time && millis(&prior["until"]) <= time + 30000 {
            return None;
        }
        apply = plan(prior, time)? && *seen;
        Some(json!({"until":time+30000,"owner":tag}))
    })?;
    if !claimed {
        return Ok(());
    }
    let mut result = observe(ctx, apply).unwrap_or_else(|_| json!({"state":"skip"}));
    result["at"] = json!(time);
    *seen = result["state"] == "hidden";
    let ok = monitor::replace_mark(ctx, "memoryState", |prior| {
        (prior["owner"] == tag).then(|| result.clone())
    })?;
    if ok && result["state"] == "trimmed" {
        monitor::replace_mark(ctx, "memoryLast", |_| Some(result))?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delay() {
        let h = json!({"state":"hidden","at":1000});
        assert_eq!(plan(&h, 10001), None);
        assert_eq!(plan(&h, 310000), Some(true));
        assert_eq!(plan(&h, 900000), Some(false));
        assert_eq!(plan(&json!({"state":"trimmed","at":1000}), 1200000), None);
    }
}
#[cfg(test)]
#[path = "../../../tests/rust-memory-policy.rs"]
mod policy_qa;
