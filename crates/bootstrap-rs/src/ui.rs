//! 原生任务对话框只使用当前用户权限。升级提交开始后锁定取消按钮，避免打断原子切换。
use super::*;
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::*, WindowsAndMessaging::*},
};
const CANCEL_ID: i32 = 2;
const ACTION_ID: i32 = 101;
fn dialog(header: &str, body: &str, primary: &str, exit: &str, default: i32) -> bool {
    let title = wide("Codex Studio 安装向导");
    let head = wide(header);
    let text = wide(body);
    let yes = wide(primary);
    let no = wide(exit);
    let foot = wide(format!(
        "Codex Studio {VERSION}　·　Windows x64　·　非官方项目"
    ));
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: ACTION_ID,
            pszButtonText: yes.as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: CANCEL_ID,
            pszButtonText: no.as_ptr(),
        },
    ];
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hInstance: unsafe { GetModuleHandleW(null()) },
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: title.as_ptr(),
        pszMainInstruction: head.as_ptr(),
        pszContent: text.as_ptr(),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: 1usize as _,
        },
        cButtons: 2,
        pButtons: buttons.as_ptr(),
        nDefaultButton: default,
        pszFooter: foot.as_ptr(),
        cxWidth: 308,
        ..Default::default()
    };
    let mut chosen = 0i32;
    let hr = unsafe { TaskDialogIndirect(&config, &mut chosen, null_mut(), null_mut()) };
    if hr < 0 {
        let message = wide(format!("{header}\n\n{body}\n\n是否{primary}？"));
        return unsafe {
            MessageBoxW(
                null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_ICONQUESTION | MB_YESNO | MB_DEFBUTTON2,
            ) == IDYES
        };
    }
    chosen == ACTION_ID
}
pub(super) fn welcome(o: &Options) -> bool {
    let update = o.target.join(".codex-studio-install.json").is_file();
    let action = if update { "更新" } else { "安装" };
    let details = if update {
        "这是独立安装向导。点击“更新”后，请保存工作并从系统托盘退出 Studio 和 Skydive。向导会等待它们退出并自动继续，无需重新打开 Codex。\n\n等待时可以取消。升级保留聊天、配置和上一版程序，默认先备份。"
    } else {
        "默认使用 Rust 窗口，保留官方备用窗口和 Skydive。固定引擎 0.177.4。安装器通过官方直链验证并提取界面，不依赖 Microsoft Store。与本机 Codex 共享聊天及配置；本地用量统计可关闭。"
    };
    let info = format!(
        "{details}\n\n请预留 10 GB 磁盘空间。安装位置：\n{}",
        o.target.display()
    );
    dialog(
        &format!("{action} Codex Studio {VERSION}"),
        &info,
        action,
        "取消",
        ACTION_ID,
    )
}
pub(super) fn success(o: &Options, message: &str) -> bool {
    dialog(
        "Codex Studio 已就绪",
        &format!(
            "{message}\n\n程序位置：{}\n\n默认进入 Rust 窗口。可从设置切换官方窗口，或使用开始菜单的“原版界面（备用）”。",
            o.target.display()
        ),
        "打开 Studio",
        "完成",
        CANCEL_ID,
    )
}
pub(super) fn error(f: &Failure) {
    let text = wide(format!("{}\n\n错误代码：{}", f.text, f.code));
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            wide("Codex Studio 安装向导").as_ptr(),
            MB_ICONERROR | MB_OK,
        );
    }
}

struct Progress {
    wake: HANDLE,
    rx: mpsc::Receiver<Notice>,
    state: Arc<AtomicU8>,
    done: RefCell<Option<Result<String>>>,
    locked: Cell<bool>,
    marquee: Cell<bool>,
    ready: Cell<Option<Sender<()>>>,
}
fn send(hwnd: HWND, id: i32, a: usize, b: isize) {
    unsafe {
        SendMessageW(hwnd, id as u32, a, b);
    }
}
fn caption(hwnd: HWND, text: &str) {
    let w = wide(text);
    send(
        hwnd,
        TDM_SET_ELEMENT_TEXT,
        TDE_CONTENT as usize,
        w.as_ptr() as isize,
    );
}
impl Progress {
    fn start(&self) {
        if let Some(tx) = self.ready.take() {
            let _ = tx.send(());
        }
    }
    fn lock(&self, hwnd: HWND) {
        if !self.locked.replace(true) {
            send(hwnd, TDM_ENABLE_BUTTON, CANCEL_ID as usize, 0);
        }
    }
    fn update(&self, hwnd: HWND) {
        // 再点桌面入口只唤回原向导，不启动另一个程序去占用待切换的目录。
        if !self.wake.is_null()
            && unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(self.wake, 0) }
                == 0
        {
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                FlashWindow(hwnd, 1);
            }
        }
        if self.done.borrow().is_some() {
            return;
        }
        if self.state.load(Ordering::Acquire) != 0 {
            self.lock(hwnd)
        }
        let mut last = None;
        loop {
            let result = match self.rx.try_recv() {
                Ok(Notice::Progress(text, pos)) => {
                    last = Some((text, pos));
                    continue;
                }
                Ok(Notice::Done(r)) => r,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err(Failure::new(20, "安装任务提前结束。"))
                }
            };
            *self.done.borrow_mut() = Some(result);
            send(hwnd, TDM_ENABLE_BUTTON, CANCEL_ID as usize, 1);
            // 回调可能重入。等当前计时消息返回后再关闭对话框。
            unsafe {
                PostMessageW(hwnd, TDM_CLICK_BUTTON as u32, CANCEL_ID as usize, 0);
            }
            return;
        }
        if let Some((text, pos)) = last {
            if self.state.load(Ordering::Acquire) != CANCEL {
                caption(hwnd, &text)
            }
            if self.marquee.replace(pos.is_none()) != pos.is_none() {
                send(
                    hwnd,
                    TDM_SET_MARQUEE_PROGRESS_BAR,
                    pos.is_none() as usize,
                    0,
                );
                send(
                    hwnd,
                    TDM_SET_PROGRESS_BAR_MARQUEE,
                    pos.is_none() as usize,
                    28,
                );
            }
            if let Some(p) = pos {
                send(hwnd, TDM_SET_PROGRESS_BAR_POS, p.min(100) as usize, 0)
            }
        }
    }
}
// 回调在本线程同步创建和销毁。只借用进度接收端，不持有工作线程发来的字符串指针。
unsafe extern "system" fn events(hwnd: HWND, msg: u32, w: WPARAM, _l: LPARAM, user: isize) -> i32 {
    let data = unsafe { &*(user as *const Progress) };
    if msg == TDN_CREATED as u32 {
        data.start()
    }
    if msg == TDN_TIMER as u32 || msg == TDN_CREATED as u32 {
        data.update(hwnd)
    }
    if msg == TDN_BUTTON_CLICKED as u32 && w == CANCEL_ID as usize {
        if data.done.borrow().is_some() {
            return 0;
        }
        if data
            .state
            .compare_exchange(0, CANCEL, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            caption(hwnd, "正在取消操作并清理本次临时文件…");
        }
        data.lock(hwnd);
        return 1;
    }
    0
}
fn caption_fallback(data: &Progress) {
    if data.done.borrow().is_none() {
        #[cfg(not(test))]
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(
                    "当前系统未能显示进度条。安装仍在进行，完成后会显示结果，请不要重复运行向导。",
                )
                .as_ptr(),
                wide("Codex Studio").as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }
}
pub(super) fn progress(
    rx: mpsc::Receiver<Notice>,
    state: Arc<AtomicU8>,
    ready: Sender<()>,
    wake: HANDLE,
) -> Result<String> {
    let title = wide("Codex Studio 安装向导");
    let header = wide(format!("正在安装 Codex Studio {VERSION}"));
    let subtitle = wide("正在读取本地安装清单…");
    let cancel = wide("取消");
    let footer = wide("验证完成后才切换程序。聊天和配置保留在本机。");
    let b = TASKDIALOG_BUTTON {
        nButtonID: CANCEL_ID,
        pszButtonText: cancel.as_ptr(),
    };
    let data = Progress {
        wake,
        rx,
        state,
        ready: Cell::new(Some(ready)),
        done: RefCell::new(None),
        locked: Cell::new(false),
        marquee: Cell::new(false),
    };
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hInstance: unsafe { GetModuleHandleW(null()) },
        dwFlags: TDF_CALLBACK_TIMER | TDF_SHOW_PROGRESS_BAR | TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: title.as_ptr(),
        pszMainInstruction: header.as_ptr(),
        pszContent: subtitle.as_ptr(),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: 1usize as _,
        },
        cButtons: 1,
        pButtons: &b,
        nDefaultButton: CANCEL_ID,
        pszFooter: footer.as_ptr(),
        pfCallback: Some(events),
        lpCallbackData: (&data as *const Progress) as isize,
        cxWidth: 308,
        ..Default::default()
    };
    let mut button = 0;
    let hr = unsafe { TaskDialogIndirect(&config, &mut button, null_mut(), null_mut()) };
    data.start();
    if hr < 0 {
        caption_fallback(&data);
    }
    if let Some(r) = data.done.take() {
        return r;
    }
    while let Ok(m) = data.rx.recv() {
        if let Notice::Done(r) = m {
            return r;
        }
    }
    Err(Failure::new(20, "安装任务没有返回结果。"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread, time::Instant};
    use windows_sys::Win32::System::{
        StationsAndDesktops::*,
        Threading::{GetCurrentProcessId, GetCurrentThreadId},
    };
    unsafe extern "system" fn collect(window: HWND, out: isize) -> i32 {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(window, &mut pid);
        }
        let mut name = [0u16; 64];
        if pid == unsafe { GetCurrentProcessId() } && unsafe { IsWindowVisible(window) } != 0 {
            let len = unsafe { GetWindowTextW(window, name.as_mut_ptr(), 64) }.max(0) as usize;
            if String::from_utf16_lossy(&name[..len]) == "Codex Studio 安装向导" {
                unsafe { *(out as *mut HWND) = window }
                return 0;
            }
        }
        1
    }
    fn drive(desk: usize, button: usize) -> thread::JoinHandle<bool> {
        thread::spawn(move || {
            let before = Instant::now();
            while before.elapsed() < Duration::from_secs(8) {
                let mut window: HWND = null_mut();
                unsafe {
                    EnumDesktopWindows(
                        desk as HDESK,
                        Some(collect),
                        (&mut window as *mut HWND) as isize,
                    );
                }
                if !window.is_null() {
                    thread::sleep(Duration::from_millis(110));
                    // 新版公共控件用 DirectUI 绘制按钮，不为每个按钮创建单独 HWND。
                    return unsafe {
                        PostMessageW(window, TDM_CLICK_BUTTON as u32, button, 0) != 0
                    };
                }
                thread::sleep(Duration::from_millis(15))
            }
            false
        })
    }
    #[test]
    #[ignore = "只在独立测试桌面显示本进程自己的对话框。不会切换桌面或运行安装助手。"]
    fn native_wizard() {
        let name = wide(format!("studio-ui-{}", uuid::Uuid::new_v4().simple()));
        let desk = unsafe {
            CreateDesktopW(
                name.as_ptr(),
                null(),
                null(),
                0,
                DESKTOP_READOBJECTS
                    | DESKTOP_WRITEOBJECTS
                    | DESKTOP_ENUMERATE
                    | DESKTOP_CREATEWINDOW,
                null(),
            )
        };
        assert!(!desk.is_null(), "无法创建本次测试用的隔离桌面");
        let original = unsafe { GetThreadDesktop(GetCurrentThreadId()) };
        assert_ne!(unsafe { SetThreadDesktop(desk) }, 0);
        let dir = tempfile::tempdir().unwrap();
        let opts = Options {
            target: dir.path().join("Codex Studio"),
            quiet: false,
            desktop: false,
            portable: true,
            verify: false,
        };
        for id in [CANCEL_ID, ACTION_ID] {
            let visitor = drive(desk as usize, id as usize);
            let chosen = welcome(&opts);
            assert!(visitor.join().unwrap());
            assert_eq!(chosen, id == ACTION_ID);
        }
        for cancel in [true, false] {
            let (tx, rx) = mpsc::channel();
            let state = Arc::new(AtomicU8::new(0));
            let mode = state.clone();
            let (ready, wait) = mpsc::channel();
            let task = thread::spawn(move || {
                wait.recv().unwrap();
                tx.send(Notice::Progress("正在验证测试材料…".into(), Some(46)))
                    .unwrap();
                thread::sleep(Duration::from_millis(1100));
                let r = if mode.load(Ordering::Acquire) == CANCEL {
                    Err(Failure::new(1602, "取消测试。"))
                } else {
                    mode.store(APPLY, Ordering::Release);
                    tx.send(Notice::Progress("正在写入本机模拟结果…".into(), None))
                        .unwrap();
                    thread::sleep(Duration::from_millis(400));
                    Ok("测试已完成。".into())
                };
                tx.send(Notice::Done(r)).unwrap();
            });
            let visitor = cancel.then(|| drive(desk as usize, CANCEL_ID as usize));
            let r = progress(rx, state, ready, null_mut());
            if let Some(v) = visitor {
                assert!(v.join().unwrap());
                assert_eq!(r.as_ref().unwrap_err().code, 1602);
            }
            assert_eq!(r.is_err(), cancel);
            task.join().unwrap();
        }
        let closer = drive(desk as usize, CANCEL_ID as usize);
        assert!(!success(&opts, "本次只核对原生对话框。"));
        assert!(closer.join().unwrap());
        assert!(!opts.target.exists());
        unsafe {
            SetThreadDesktop(original);
            CloseDesktop(desk);
        }
    }
}
