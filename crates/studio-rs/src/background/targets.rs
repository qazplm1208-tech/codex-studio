//! 用户主动展开选窗页时才枚举窗口。后台工作进程只能再次验证已选的那个句柄。
use crate::{Res, V, digest, json, string};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{path::Path, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{FILETIME, HWND},
    Security::*,
    System::{RemoteDesktop::ProcessIdToSessionId, Threading::*},
    UI::WindowsAndMessaging::*,
};

pub(super) struct Target {
    pub hwnd: HWND,
    pub pid: u32,
    pub key: String,
    pub program: String,
    title: String,
}
pub(super) fn protected(label: &str) -> bool {
    let clean = label
        .to_lowercase()
        .replace([' ', '&', '_', '-', '…', '.'], "");
    [
        "password",
        "pin码",
        "passcode",
        "onetimecode",
        "verification",
        "token",
        "credential",
        "privatekey",
        "secret",
        "apikey",
        "payment",
        "2fa",
        "密码",
        "口令",
        "登录",
        "登入",
        "验证码",
        "付款",
        "支付",
        "银行",
        "密钥",
        "保险库",
        "安全中心",
        "身份验证",
        "授权",
        "凭据",
        "认证",
        "转账",
        "购买",
        "signin",
        "login",
    ]
    .iter()
    .any(|x| clean.contains(x))
}
pub(super) fn blocked(label: &str) -> bool {
    protected(label)
        || [
            "删除",
            "移除",
            "关闭",
            "退出",
            "发送",
            "提交",
            "安装",
            "卸载",
            "运行",
            "执行",
            "复制",
            "剪切",
            "粘贴",
            "打开链接",
            "打印",
            "最大化",
            "最小化",
            "还原",
            "discard",
            "delete",
            "close",
            "install",
            "exit",
            "submit",
            "paste",
            "copy",
            "cut",
            "print",
            "send",
            "maximize",
            "minimize",
            "restore",
        ]
        .iter()
        .any(|x| label.to_lowercase().contains(x))
}

fn supported(program: &str, class: &str, pid: u32) -> bool {
    #[cfg(test)]
    if pid == std::process::id() && class.starts_with("studio-quiet-lab-") {
        return true;
    }
    if pid == std::process::id()
        || class.is_empty()
        || class.starts_with('#')
        || class.contains("console")
        || class.contains("credential")
        || class.contains("shell_")
    {
        return false;
    }
    // 初版只接常见文档、阅读和计算工具。浏览器、终端、系统面板和登录器不进入候选。
    matches!(
        program,
        "notepad.exe"
            | "notepad++.exe"
            | "wordpad.exe"
            | "win32calc.exe"
            | "calculatorapp.exe"
            | "calculator.exe"
            | "mspaint.exe"
            | "sumatrapdf.exe"
            | "acrord32.exe"
            | "acrobat.exe"
            | "foxitpdfreader.exe"
            | "winword.exe"
            | "excel.exe"
            | "powerpnt.exe"
            | "soffice.bin"
            | "wps.exe"
            | "et.exe"
            | "wpp.exe"
            | "sublime_text.exe"
            | "typora.exe"
            | "obsidian.exe"
    )
}
pub(super) fn foreground() -> usize {
    unsafe { GetForegroundWindow() as usize }
}
fn get(hwnd: HWND) -> Option<Target> {
    unsafe {
        let active = GetForegroundWindow();
        if hwnd.is_null()
            || active.is_null()
            || hwnd == active
            || IsWindow(hwnd) == 0
            || IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
            || GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_DISABLED != 0
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || !GetWindow(hwnd, GW_OWNER).is_null()
        {
            return None;
        }
        let (mut pid, mut current) = (0, 0);
        let tid = GetWindowThreadProcessId(hwnd, &mut pid);
        if tid == 0
            || pid == 0
            || GetWindowThreadProcessId(active, &mut current) == 0
            || current == pid
        {
            return None;
        }
        let (mut s1, mut s2) = (0, 0);
        if ProcessIdToSessionId(pid, &mut s1) == 0
            || ProcessIdToSessionId(GetCurrentProcessId(), &mut s2) == 0
            || s1 != s2
        {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let p = OwnedHandle::from_raw_handle(h);
        let mut token = null_mut();
        if OpenProcessToken(p.as_raw_handle(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut elevated: TOKEN_ELEVATION = std::mem::zeroed();
        let mut n = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&mut elevated as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut n,
        ) == 0
            || elevated.TokenIsElevated != 0
        {
            return None;
        }
        let mut path = [0u16; 1024];
        n = path.len() as u32;
        if QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut n) == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&path[..n as usize]);
        let program = Path::new(&path).file_name()?.to_str()?.to_lowercase();
        let mut class = [0u16; 256];
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        if n <= 0 {
            return None;
        }
        let class = String::from_utf16_lossy(&class[..n as usize]).to_lowercase();
        if !supported(&program, &class, pid) {
            return None;
        }
        let mut title = [0u16; 512];
        let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
        if n <= 0 || n as usize + 1 >= title.len() {
            return None;
        }
        let title = String::from_utf16_lossy(&title[..n as usize]);
        if protected(&title) {
            return None;
        }
        let [mut created, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        if GetProcessTimes(h, &mut created, &mut ended, &mut kernel, &mut user) == 0 {
            return None;
        }
        let key = digest(format!(
            "{}:{pid}:{tid}:{}:{}:{class}:{path}:{title}",
            hwnd as usize, created.dwHighDateTime, created.dwLowDateTime
        ));
        Some(Target {
            hwnd,
            pid,
            key,
            program,
            title,
        })
    }
}
#[cfg(not(test))]
unsafe extern "system" fn visit(h: HWND, opaque: windows_sys::Win32::Foundation::LPARAM) -> i32 {
    let handles = unsafe { &mut *(opaque as *mut Vec<HWND>) };
    handles.push(h);
    i32::from(handles.len() < 1024)
}
#[cfg(not(test))]
fn handles() -> Vec<HWND> {
    let mut handles = Vec::<HWND>::new();
    unsafe {
        EnumWindows(
            Some(visit),
            (&mut handles as *mut Vec<HWND>) as windows_sys::Win32::Foundation::LPARAM,
        );
    }
    handles
}
// 编译测试时，候选集合只能由专用夹具提供，完全不遍历用户现有的窗口。
#[cfg(test)]
std::thread_local! {pub(super) static FIXTURE:std::cell::Cell<HWND>=const{std::cell::Cell::new(null_mut())};}
#[cfg(test)]
fn handles() -> Vec<HWND> {
    vec![FIXTURE.get()]
}
fn candidates() -> impl Iterator<Item = Target> {
    handles().into_iter().filter_map(get).take(48)
}
pub(crate) fn options() -> Vec<V> {
    candidates().map(|t|json!({"target":t.key,"program":t.program,"title":t.title.chars().take(100).collect::<String>()})).collect()
}
fn record(t: Target) -> V {
    json!({"target":t.key,"program":t.program,"handle":t.hwnd as usize})
}
pub(crate) fn choose(key: &str) -> Res<V> {
    if !crate::hex_id(key, 64, 64) {
        return Err("请在本地列表中选择一个窗口。".into());
    }
    candidates()
        .find(|x| x.key == key)
        .map(record)
        .ok_or_else(|| "候选窗口已变化或正在前台，请刷新列表。".into())
}
pub(super) fn resolve(v: &V) -> Res<Target> {
    let h = v["handle"].as_u64().unwrap_or_default() as HWND;
    get(h)
        .filter(|x| x.key == string(&v["target"]))
        .ok_or_else(|| "窗口已转到前台、切换文档、最小化或关闭，已停止操作。".into())
}
