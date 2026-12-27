#![windows_subsystem = "windows"]
// 原版和备用界面的共同入口。网络检查与固定文件核验并行，慢网不占用首窗等待时间。
use codex_studio_runtime::{
    App, Res, V, VERSION, flag, jobs, mkdir, now, official, start_child, string,
    update_bridge::{self, Wake},
    wide,
};
use std::{
    env,
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
};

fn message(body: &str, style: u32) -> i32 {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(body).as_ptr(),
            wide("Codex Studio").as_ptr(),
            style | MB_SETFOREGROUND,
        )
    }
}
unsafe extern "system" fn handler(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_CLOSE || msg == WM_COMMAND && wparam & 0xffff == 101 {
            DestroyWindow(hwnd);
            return 0;
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}
fn progress(rx: mpsc::Receiver<String>, stop: Arc<AtomicBool>) {
    unsafe {
        let name = wide("CodexStudio.Rust.Progress");
        let instance = GetModuleHandleW(null());
        let width = 448;
        let height = 152;
        let class = WNDCLASSW {
            lpfnWndProc: Some(handler),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: 16usize as _,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return;
        }
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            wide("正在下载 Codex Studio").as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return;
        }
        let text = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            wide("正在核对下载信息…").as_ptr(),
            WS_CHILD | WS_VISIBLE,
            20,
            21,
            392,
            32,
            window,
            null_mut(),
            instance,
            null(),
        );
        CreateWindowExW(
            0,
            wide("BUTTON").as_ptr(),
            wide("取消下载").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            314,
            60,
            100,
            30,
            window,
            101usize as _,
            instance,
            null(),
        );
        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if IsWindow(window) == 0 {
                stop.store(true, Ordering::Relaxed);
                break;
            }
            match rx.recv_timeout(Duration::from_millis(60)) {
                Ok(value) => {
                    SetWindowTextW(text, wide(value).as_ptr());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => {
                    DestroyWindow(window);
                    break;
                }
            }
        }
    }
}
fn choose(body: &str) -> i32 {
    use windows_sys::Win32::UI::Controls::*;
    let title = wide("更新 Codex Studio");
    let head = wide("有新的 Studio 正式版");
    let text = wide(body);
    let strings = [wide("下载并安装"), wide("查看发行说明"), wide("稍后")];
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: 101,
            pszButtonText: strings[0].as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: 102,
            pszButtonText: strings[1].as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: 2,
            pszButtonText: strings[2].as_ptr(),
        },
    ];
    let info = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hInstance: unsafe { GetModuleHandleW(null()) },
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: title.as_ptr(),
        pszMainInstruction: head.as_ptr(),
        pszContent: text.as_ptr(),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: 1usize as _,
        },
        cButtons: 3,
        pButtons: buttons.as_ptr(),
        nDefaultButton: 2,
        cxWidth: 302,
        ..Default::default()
    };
    let mut button = 2;
    if unsafe { TaskDialogIndirect(&info, &mut button, null_mut(), null_mut()) } < 0 {
        return if message(body, MB_YESNO | MB_DEFBUTTON2 | MB_ICONINFORMATION) == IDYES {
            101
        } else {
            2
        };
    }
    button
}
fn offer(ctx: &App, info: V, late: bool, from_window: bool) -> Res<bool> {
    let title = format!(
        "发现 Codex Studio {}，当前为 {}。\n安装包约 {} MiB，来自 GitHub 的 qazplm1208-tech/codex-studio。\n\n{}下载并核对 SHA-256 后打开安装向导？",
        string(&info["version"]),
        VERSION,
        info["size"].as_u64().unwrap_or_default().div_ceil(1048576),
        if late {
            "聊天窗口已启动。请先点下载，待独立安装向导打开后再从托盘退出 Studio 和 Skydive。向导会等待退出。\n\n"
        } else {
            "无需打开聊天窗口。若 Studio 仍在运行，独立向导会等待它退出。\n\n"
        }
    );
    match choose(&title) {
        101 => (),
        102 => {
            jobs::open_notes(string(&info["version"]))?;
            return Ok(false);
        }
        _ => return Ok(false),
    }
    let version = string(&info["version"]);
    if from_window {
        jobs::start(ctx, "download", version)?;
        return Ok(true);
    }
    let job = jobs::accepted(ctx, version)?;
    transfer(ctx, string(&job["id"]), Some(info))
}

fn transfer(ctx: &App, id: &str, info: Option<V>) -> Res<bool> {
    let Some(task) = jobs::claim(ctx, id)? else {
        return Ok(false);
    };
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let ui = thread::spawn(move || progress(rx, flag));
    let mut last = 0;
    let result = task.run(ctx, info, |current, size| {
        let time = now();
        if time - last >= 180 || current == size {
            last = time;
            let _ = tx.send(format!(
                "已下载 {:.1} / {:.1} MiB    {:.1}%",
                current as f64 / 1048576.,
                size as f64 / 1048576.,
                100. * current as f64 / size.max(1) as f64
            ));
        }
        !stop.load(Ordering::Relaxed)
    });
    drop(tx);
    let _ = ui.join();
    result
}

fn check(ctx: &App, from_window: bool) -> Res<bool> {
    match studio_release::check(&ctx.store, VERSION)? {
        None => {
            message(
                &format!("当前已经是最新正式版 {VERSION}。"),
                MB_OK | MB_ICONINFORMATION,
            );
            Ok(false)
        }
        Some(info) => offer(ctx, info, from_window, from_window),
    }
}
// 启动前最多借用已花在本机核验上的时间。当次网络结果尚未返回时，交给启动后的路径处理。
fn initial_budget(elapsed: Duration) -> Duration {
    Duration::from_millis(200).saturating_sub(elapsed)
}
fn requested(args: &[String]) -> Option<&str> {
    args.iter()
        .find_map(|v| v.strip_prefix("--studio-thread="))
        .filter(|v| v.len() == 36 && uuid::Uuid::parse_str(v).is_ok())
}
/// 无参数和 --rust 首选 Direct2D；--custom 保留原先手工创建的经典 Rust 入口。
fn select_ui(args: &[String]) -> (&'static str, bool) {
    for (name, flag) in [
        ("official", "--official"),
        ("skydive", "--skydive"),
        ("dot", "--dot"),
        ("stock", "--stock"),
    ] {
        if args.iter().any(|v| v == flag) {
            return (name, false);
        }
    }
    (
        "custom",
        args.iter().any(|s| s == "--custom" || s == "--classic"),
    )
}
fn start() -> Res<()> {
    let app = App::discover()?;
    let args: Vec<_> = env::args().skip(1).collect();
    if let Some(n) = args.iter().position(|s| s == "--studio-maintenance") {
        let arg = args.get(n + 1).ok_or("维护请求不完整。")?;
        if matches!(arg.as_str(), "update" | "window") {
            if update_bridge::installing(&app) {
                return Ok(());
            }
            if let Some(id) = jobs::pending_update(&app) {
                if arg == "window" {
                    jobs::wake(&app);
                } else {
                    transfer(&app, &id, None)?;
                }
            } else {
                check(&app, arg == "window")?;
            }
            return Ok(());
        }
        // 插件页已经展示进度和错误，后台维护进程不再弹出窗口。
        let _ = jobs::worker(&app, arg);
        return Ok(());
    }
    let (mode, classic) = select_ui(&args);
    let thread = requested(&args);
    let custom = mode == "custom";
    let verify = args.iter().any(|x| x == "--verify-only");
    let normal = matches!(mode, "official" | "custom") && thread.is_none() && !verify;
    let cfg = app.config()?;
    mkdir(&app.store)?;
    if !verify && update_bridge::installing(&app) {
        return Ok(());
    }
    let resume = normal.then(|| jobs::pending_update(&app)).flatten();
    if let Some(id) = &resume {
        match transfer(&app, id, None) {
            Ok(true) => return Ok(()),
            Ok(false) if jobs::pending_update(&app).is_some() => return Ok(()),
            Err(e) => {
                message(&e, MB_ICONWARNING);
            }
            _ => (),
        }
    }
    let enable = normal && resume.is_none() && flag(&cfg["checkStudioUpdates"]);
    let (tx, rx) = mpsc::channel();
    let began = Instant::now();
    if enable {
        let store = app.store.clone();
        thread::spawn(move || {
            let _ = tx.send(studio_release::check(&store, VERSION));
        });
    }
    // 手动回退或上次握手失败时，更新模块会保留现有原版界面。
    if !custom && !verify {
        let _ = official::update(&app, "auto");
    }
    if custom && !verify {
        official::verify_frontend(&app)?;
    } else {
        official::verify_install(&app, custom, !custom)?;
    }
    if args.iter().any(|x| x == "--verify-only") {
        return Ok(());
    }
    let mut waiting = false;
    if enable {
        let grace = if custom {
            Duration::ZERO
        } else {
            initial_budget(began.elapsed())
        };
        match rx.recv_timeout(grace) {
            Ok(Ok(Some(info))) => match offer(&app, info, false, false) {
                Ok(true) => return Ok(()),
                Err(e) => {
                    message(&e, MB_ICONWARNING);
                }
                _ => (),
            },
            Err(mpsc::RecvTimeoutError::Timeout) => waiting = true,
            _ => (),
        }
    }
    // 必须在创建窗口之前建立接收端。启动器与插件不共享生命周期；
    // 它只等自己的窗口句柄和本安装的更新事件，既不扫描窗口也不定时查询网络。
    if update_bridge::installing(&app) {
        return Ok(());
    }
    let receiver = update_bridge::Receiver::listen(&app);
    let mut command = official::launch_plan(&app, mode, thread)?;
    if classic {
        command.arg("--classic");
    }
    let client = start_child(&mut command)?;
    if normal {
        official::prefetch(&app);
    }
    let check_end = Instant::now() + Duration::from_secs(110);
    if let Some(receiver) = receiver {
        loop {
            let event = receiver.wait(&client, waiting);
            if !matches!(event, Wake::Tick)
                && let Some(id) = jobs::pending_update(&app)
            {
                waiting = false;
                if let Err(e) = transfer(&app, &id, None) {
                    message(&e, MB_ICONWARNING);
                }
            }
            if matches!(event, Wake::Closed) {
                break;
            }
            if waiting {
                match rx.try_recv() {
                    Ok(Ok(Some(info))) => {
                        waiting = false;
                        if jobs::pending_update(&app).is_none()
                            && !update_bridge::installing(&app)
                            && let Err(e) = offer(&app, info, true, false)
                        {
                            message(&e, MB_ICONWARNING);
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) if Instant::now() < check_end => (),
                    _ => waiting = false,
                }
            }
        }
    } else if waiting
        && let Ok(Ok(Some(info))) = rx.recv_timeout(Duration::from_secs(110))
        && let Err(e) = offer(&app, info, true, false)
    {
        message(&e, MB_ICONWARNING);
    }
    Ok(())
}
fn main() {
    if let Err(e) = start() {
        if !env::args().any(|s| s == "--verify-only") {
            message(&format!("启动未完成。\n{e}"), MB_ICONERROR);
        }
        std::process::exit(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_network_gate() {
        assert_eq!(initial_budget(Duration::ZERO), Duration::from_millis(200));
        assert_eq!(
            initial_budget(Duration::from_millis(190)),
            Duration::from_millis(10)
        );
        assert_eq!(initial_budget(Duration::from_secs(20)), Duration::ZERO);
        let (tx, rx) = mpsc::channel();
        assert!(matches!(
            rx.recv_timeout(initial_budget(Duration::from_secs(1))),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        tx.send(1).unwrap();
        assert_eq!(rx.recv().unwrap(), 1)
    }
    #[test]
    fn primary_and_fallback() {
        assert_eq!(select_ui(&[]), ("custom", false));
        assert_eq!(select_ui(&["--rust".into()]), ("custom", false));
        assert_eq!(select_ui(&["--custom".into()]), ("custom", true));
        for original in ["official", "skydive", "dot", "stock"] {
            assert_eq!(select_ui(&[format!("--{original}")]), (original, false));
        }
    }
    #[test]
    fn thread_links() {
        assert_eq!(requested(&["--studio-thread=../x".into()]), None);
        let id = uuid::Uuid::new_v4().to_string();
        let arg = format!("--studio-thread={id}");
        assert_eq!(requested(&[arg]), Some(id.as_str()));
    }
}
