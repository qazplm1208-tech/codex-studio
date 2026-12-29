//! 仅创建本测试进程自己的无激活、鼠标穿透控件。绝不选取或操作用户已有的窗口。
use super::*;
use crate::wide;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::{
    Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetClipboardSequenceNumber() -> u32;
}

fn lab() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let app = App {
        store: root.join("storage"),
        local: root.clone(),
        home: root.clone(),
        sqlite: root.clone(),
        root,
    };
    crate::save(app.prefs(), &json!({})).unwrap();
    (dir, app)
}
fn command(worker: &mut Service, args: V) -> V {
    let input =
        json!({"owner":"00112233445566778899aabbccddeeff","scope":args["scope"],"args":args});
    worker.handle(&serde_json::to_vec(&input).unwrap()).unwrap()
}
fn pause(ctx: &App, mode: &str) {
    authorization::control(ctx, &json!({"mode":mode,"accept":true})).unwrap();
}
#[test]
fn private_session_and_stop() {
    let (_d, app) = lab();
    let mut service = Service::new(&app);
    let pending = command(&mut service, json!({"scope":"window","action":"read"}));
    assert_eq!(pending["ok"], false);
    assert!(string(&pending["data"]["error"]).contains("请求码"));
    let v = authorization::status(&app, &V::Null).unwrap();
    assert_eq!(v["requests"].as_array().unwrap().len(), 1);
    assert!(service.handle(br#"{"owner":"0123456789abcdef0123456789abcdef","scope":"web","args":{"scope":"web","action":"help"}}"#).is_err());
    assert!(!service.heartbeat(Duration::from_secs(301)));
    assert!(service.heartbeat(Duration::from_secs(245)));
    pause(&app, "pause");
    assert!(!service.heartbeat(Duration::ZERO));
    assert_eq!(
        authorization::status(&app, &V::Null).unwrap()["requests"],
        json!([])
    );
    pause(&app, "resume");
    assert!(!service.heartbeat(Duration::ZERO));
    assert_eq!(
        command(&mut service, json!({"scope":"window","action":"read"}))["ok"],
        false
    )
}
fn authorize(ctx: &App, worker: &mut Service, handle: HWND, interact: bool) {
    targets::FIXTURE.set(handle);
    let notice = command(worker, json!({"scope":"window","action":"read"}));
    assert_eq!(notice["ok"], false);
    assert!(!notice.to_string().contains("Studio 合成测试"));
    let state = authorization::status(ctx, &V::Null).unwrap();
    let code = &state["requests"][0]["code"];
    assert!(string(&notice["data"]["error"]).contains(&code.as_str().unwrap().to_owned()));
    let table = crate::page::render(ctx, "computer", &json!({"choose":code})).unwrap();
    assert!(string(&table["html"]).contains("Studio 合成测试"));
    let options = authorization::status(ctx, code).unwrap();
    assert_eq!(options["options"].as_array().unwrap().len(), 1);
    let target = &options["options"][0]["target"];
    let mut args = json!({"code":code,"target":target,"interact":interact,"accept":false});
    assert!(crate::operations::call(ctx, "studio_bind", &args).is_err());
    args["accept"] = json!(true);
    crate::operations::call(ctx, "studio_bind", &args).unwrap();
    assert!(crate::operations::call(ctx, "studio_bind", &args).is_err());
}
static CLICKS: AtomicUsize = AtomicUsize::new(0);
unsafe extern "system" fn fixture_handler(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_COMMAND && w == 101 {
        CLICKS.fetch_add(1, Ordering::Relaxed);
        return 0;
    }
    if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    unsafe { DefWindowProcW(h, msg, w, l) }
}
struct Fixture {
    h: HWND,
    edit: HWND,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Fixture {
    fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let thread = std::thread::spawn(move || unsafe {
            let class = wide(format!("studio-quiet-lab-{}", id()));
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(fixture_handler),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..Default::default()
            };
            assert!(RegisterClassW(&wc) != 0);
            let root = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                class.as_ptr(),
                wide("Studio 合成测试").as_ptr(),
                WS_POPUP | WS_BORDER,
                30,
                60,
                340,
                355,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            assert!(!root.is_null());
            SetLayeredWindowAttributes(root, 0, 0, LWA_ALPHA);
            let add = |kind: &str, title: &str, style: u32, index: usize| {
                let child = CreateWindowExW(
                    0,
                    wide(kind).as_ptr(),
                    wide(title).as_ptr(),
                    WS_CHILD | WS_VISIBLE | style,
                    12,
                    10 + ((index - 101) as i32) * 34,
                    250,
                    30,
                    root,
                    index as HMENU,
                    instance,
                    null(),
                );
                assert!(!child.is_null());
                child
            };
            add("BUTTON", "检查项目", BS_PUSHBUTTON as u32, 101);
            let edit = add("EDIT", "", WS_BORDER | ES_AUTOHSCROLL as u32, 102);
            add("BUTTON", "标记项目", BS_AUTOCHECKBOX as u32, 103);
            add("STATIC", "本地样本", 0, 104);
            add(
                "EDIT",
                "protected-sample",
                WS_BORDER | ES_PASSWORD as u32,
                105,
            );
            // 只向这个线程刚创建的空树填测试数据，不向外部窗口发送消息。
            use windows_sys::Win32::UI::Controls::{
                ICC_TREEVIEW_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, TVI_LAST,
                TVI_ROOT, TVIF_TEXT, TVINSERTSTRUCTW, TVINSERTSTRUCTW_0, TVITEMW, TVM_INSERTITEMW,
                TVS_HASBUTTONS, TVS_LINESATROOT,
            };
            let classes = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_TREEVIEW_CLASSES,
            };
            assert_ne!(InitCommonControlsEx(&classes), 0);
            let tree = CreateWindowExW(
                0,
                wide("SysTreeView32").as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE | TVS_HASBUTTONS | TVS_LINESATROOT,
                12,
                194,
                268,
                120,
                root,
                106usize as HMENU,
                instance,
                null(),
            );
            assert!(!tree.is_null());
            let node = |parent, text: &str| {
                let mut s = wide(text);
                let entry = TVINSERTSTRUCTW {
                    hParent: parent,
                    hInsertAfter: TVI_LAST,
                    Anonymous: TVINSERTSTRUCTW_0 {
                        item: TVITEMW {
                            mask: TVIF_TEXT,
                            pszText: s.as_mut_ptr(),
                            cchTextMax: s.len() as i32,
                            ..Default::default()
                        },
                    },
                };
                let n = SendMessageW(
                    tree,
                    TVM_INSERTITEMW,
                    0,
                    (&entry as *const TVINSERTSTRUCTW) as LPARAM,
                );
                assert_ne!(n, 0);
                n
            };
            let parent = node(TVI_ROOT, "合成目录");
            node(parent, "样本项目");
            SetWindowPos(
                root,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE | SWP_SHOWWINDOW,
            );
            tx.send((root as usize, edit as usize)).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            UnregisterClassW(class.as_ptr(), instance);
        });
        let (root, edit) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        Self {
            h: root as HWND,
            edit: edit as HWND,
            thread: Some(thread),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            PostMessageW(self.h, WM_CLOSE, 0, 0);
        }
        self.thread.take().unwrap().join().unwrap()
    }
}
fn marks() -> (usize, i32, i32, u32) {
    let mut p = POINT::default();
    unsafe {
        assert_ne!(GetCursorPos(&mut p), 0);
        (
            targets::foreground(),
            p.x,
            p.y,
            GetClipboardSequenceNumber(),
        )
    }
}
#[test]
#[ignore = "仅对本进程创建的透明、不可激活测试窗口做真实 UI Automation 验收。"]
fn native_patterns() {
    let (_d, app) = lab();
    let start = marks();
    let win = Fixture::new();
    let mut worker = Service::new(&app);
    authorize(&app, &mut worker, win.h, false);
    let read = json!({"scope":"window","action":"read","full":true});
    let ro = command(&mut worker, read.clone());
    assert_eq!(ro["ok"], true, "{ro}");
    assert_eq!(ro["data"]["interaction"], false);
    assert!(!ro.to_string().contains("protected-sample"));
    assert!(
        ro["data"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["disabled"] == true)
    );
    let bid = ro["data"]["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["role"] == "button")
        .unwrap()["id"]
        .clone();
    assert_eq!(
        command(
            &mut worker,
            json!({"scope":"window","action":"click","id":bid,"revision":ro["data"]["revision"]})
        )["ok"],
        false
    );
    assert_eq!(CLICKS.load(Ordering::Relaxed), 0);
    let mut unrelated = Service::new(&app);
    assert_eq!(command(&mut unrelated, read.clone())["ok"], false);
    drop(unrelated);
    pause(&app, "revoke");
    authorize(&app, &mut worker, win.h, true);
    let r = command(&mut worker, read.clone());
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["data"]["interaction"], true);
    let controls = r["data"]["controls"].as_array().unwrap();
    let find = |role: &str| {
        controls
            .iter()
            .find(|v| v["role"] == role)
            .unwrap_or_else(|| panic!("缺少 {role}: {r}"))["id"]
            .clone()
    };
    assert_eq!(
        controls.iter().filter(|e| e["role"] == "edit").count(),
        1,
        "{r}"
    );
    let batch = json!({"scope":"window","action":"batch","revision":r["data"]["revision"],"full":true,"steps":[
        {"action":"fill","id":find("edit"),"value":"合成内容"},
        {"action":"check","id":find("checkbox"),"value":"true"},
        {"action":"click","id":find("button")}
    ]});
    let done = command(&mut worker, batch);
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(done["data"]["completed"], 3);
    assert!(
        done["data"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["checked"] == true),
        "{done}"
    );
    let mut buf = [0u16; 32];
    let n = unsafe { GetWindowTextW(win.edit, buf.as_mut_ptr(), 32) };
    assert_eq!(String::from_utf16_lossy(&buf[..n as usize]), "合成内容");
    for _ in 0..20 {
        if CLICKS.load(Ordering::Relaxed) > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10))
    }
    assert_eq!(CLICKS.load(Ordering::Relaxed), 1);
    let expand = command(
        &mut worker,
        json!({"scope":"window","action":"expand","value":"true","revision":done["data"]["revision"],"id":find("tree"),"full":true}),
    );
    assert_eq!(expand["ok"], true, "{expand}");
    let items = expand["data"]["controls"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|v| v["label"] == "合成目录" && v["expanded"] == true),
        "{expand}"
    );
    let child = items
        .iter()
        .find(|v| v["label"] == "样本项目")
        .unwrap_or_else(|| panic!("子节点没有显示：{expand}"));
    let selected = command(
        &mut worker,
        json!({"scope":"window","action":"select","id":child["id"],"revision":expand["data"]["revision"],"full":true}),
    );
    assert_eq!(selected["ok"], true, "{selected}");
    assert!(
        selected["data"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == child["id"] && v["selected"] == true),
        "{selected}"
    );
    pause(&app, "revoke");
    assert_eq!(command(&mut worker, read)["ok"], false);
    drop(worker);
    targets::FIXTURE.set(null_mut());
    drop(win);
    let end = marks();
    println!(
        "前台一致={}，鼠标位置一致={}，剪贴板序列一致={}",
        start.0 == end.0,
        (start.1, start.2) == (end.1, end.2),
        start.3 == end.3
    );
    assert!(start == end);
}

fn check_marks(before: (usize, i32, i32, u32), step: usize) {
    let after = marks();
    assert!(
        before == after,
        "第 {step} 步：前台一致={}，指针一致={}，剪贴板序列一致={}",
        before.0 == after.0,
        (before.1, before.2) == (after.1, after.2),
        before.3 == after.3
    );
}
// libtest 不处理 --studio-web-owner。只替换所有者的程序路径，握手、作业与目录回收仍走正式实现。
pub(super) fn web_owner_runtime(harness: &std::path::Path) -> std::path::PathBuf {
    let exe = std::path::PathBuf::from(
        std::env::var_os("LC_RUNTIME_EXE").expect("请用 LC_RUNTIME_EXE 指定本次隔离测试的运行时。"),
    );
    assert!(
        exe.is_absolute() && exe.ends_with("desktop/resources/app/StudioRuntime.exe"),
        "LC_RUNTIME_EXE 必须是以 desktop/resources/app/StudioRuntime.exe 结尾的绝对路径。"
    );
    assert_ne!(exe.as_path(), harness, "不能用测试程序充当目录所有者。");
    crate::guard(exe.parent().unwrap()).expect("隔离运行时的目录不能包含联接。");
    exe
}

#[test]
#[ignore = "需 LC_RUNTIME_EXE 指定隔离运行时；启用 B22 连续操作 20 次，检查焦点、鼠标、剪贴板与差量。"]
fn quiet_web_loop() {
    use std::net::TcpListener;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", server.local_addr().unwrap());
    let response = std::thread::spawn(move || {
        let (mut socket, _) = server.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        let _ = socket.read(&mut [0; 2048]);
        let page = format!(
            r#"<!doctype html><meta charset="utf-8"><style>p{{font-size:11px;line-height:13px;margin:0}}</style><button onclick="document.querySelector('b').textContent=++i">计数</button><b>0</b>{}<script>let i=0</script>"#,
            (0..52)
                .map(|i| format!("<p>这行本机测试状态不会变化，编号 {i}</p>"))
                .collect::<String>()
        );
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",page.len()).unwrap();
    });
    let (_dir, ctx) = lab();
    assert!(crate::revisions::enabled(&ctx, "B22"), "回环必须启用 B22。");
    let mut service = Service::new(&ctx);
    let before = marks();
    let page = command(
        &mut service,
        json!({"scope":"web","action":"open","url":url}),
    );
    assert_eq!(page["ok"], true, "{page}");
    response.join().unwrap();
    check_marks(before, 0);
    let button = &page["data"]["controls"][0]["id"];
    let mut revision = page["data"]["revision"].clone();
    let (mut deltas, mut full) = (0, 0);
    let began = Instant::now();
    for i in 1..=20 {
        let v = command(
            &mut service,
            json!({"scope":"web","action":"click","id":button,"revision":revision}),
        );
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(v["data"]["base"], revision);
        assert_eq!(v["data"]["changes"]["splice"]["insert"][0], i.to_string());
        revision = v["data"]["revision"].clone();
        let mut picture = service.web.last.state.clone();
        picture["revision"] = revision.clone();
        picture["full"] = json!(true);
        picture["completed"] = json!(1);
        deltas += v["data"].to_string().len();
        full += picture.to_string().len();
        check_marks(before, i);
    }
    let elapsed = began.elapsed().as_millis();
    assert_eq!(
        command(&mut service, json!({"scope":"web","action":"close"}))["closed"],
        true
    );
    check_marks(before, 21);
    assert!(deltas * 4 < full);
    println!(
        "后台网页连续 20 次，共 {elapsed} 毫秒，差量 {deltas} 字节，同状态全量 {full} 字节；前台、鼠标与剪贴板序列均未变化。"
    );
}
