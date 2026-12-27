//! 更新请求只在当前桌面、当前安装中转交。事件没有载荷；接收方从任务表重新读取
//! 确认的版本号，重新向固定发布源取摘要，不从消息或状态文件取可执行路径。
use crate::{App, update_sync::channel};
#[cfg(test)]
use std::process::Child;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{
        CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForMultipleObjects,
    },
};

pub fn installing(app: &App) -> bool {
    signal(app, "install")
}

pub(crate) fn notify(app: &App) -> bool {
    signal(app, "request")
}
fn signal(app: &App, role: &str) -> bool {
    let name = channel(&app.root, role);
    let h = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
    if h.is_null() {
        return false;
    }
    let h = unsafe { OwnedHandle::from_raw_handle(h) };
    unsafe { SetEvent(h.as_raw_handle()) != 0 }
}

pub enum Wake {
    Request,
    Closed,
    Tick,
}
pub struct Receiver(OwnedHandle);
impl Receiver {
    pub fn listen(app: &App) -> Option<Self> {
        let name = channel(&app.root, "request");
        let h = unsafe { CreateEventW(null(), 0, 0, name.as_ptr()) };
        (!h.is_null()).then(|| Self(unsafe { OwnedHandle::from_raw_handle(h) }))
    }

    /// 在启动器里等待，不在聊天窗口、插件或其作业内启动安装器。正常空闲没有轮询。
    /// 请求排在窗口退出之前；同时就绪时先接请求。
    pub fn wait(&self, child: &impl AsRawHandle, checking: bool) -> Wake {
        let items = [self.0.as_raw_handle(), child.as_raw_handle()];
        let timeout = if checking { 150 } else { INFINITE };
        match unsafe { WaitForMultipleObjects(2, items.as_ptr(), 0, timeout) } {
            WAIT_OBJECT_0 => Wake::Request,
            WAIT_TIMEOUT => Wake::Tick,
            _ => Wake::Closed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{VERSION, jobs, json, save, string};
    use std::os::windows::process::CommandExt;
    use std::{
        fs,
        io::{Read, Write},
        path::Path,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    fn fixture(base: &Path) -> App {
        let ctx = App {
            root: base.join("Codex Studio"),
            local: base.join("Local"),
            store: base.join("updates"),
            home: base.join("home"),
            sqlite: base.join("home"),
        };
        fs::create_dir_all(ctx.root.join("desktop")).unwrap();
        fs::write(ctx.root.join("desktop/Codex Studio.exe"), b"not a program").unwrap();
        save(ctx.prefs(), &json!({"checkStudioUpdates":false})).unwrap();
        ctx
    }
    #[test]
    fn fixture_client() {
        if std::env::var_os("STUDIO_EXIT_TEST_ONLY").is_some() {
            let _ = std::io::stdin().read(&mut [0; 1]);
        }
    }
    fn client() -> Child {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "update_bridge::tests::fixture_client"])
            .env("STUDIO_EXIT_TEST_ONLY", "1")
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }
    fn next() -> String {
        let (v, n) = VERSION.rsplit_once("-c").unwrap();
        format!("{v}-c{}", n.parse::<u32>().unwrap() + 1)
    }

    #[test]
    fn signal_before_client_exit_and_resume() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = fixture(tmp.path());
        let other = fixture(&tmp.path().join("other"));
        let reader = Receiver::listen(&ctx).unwrap();
        let mut gui = client();
        assert!(!notify(&other));
        assert!(matches!(reader.wait(&gui, true), Wake::Tick));
        assert!(jobs::start(&ctx, "download", VERSION).is_err());
        let req = jobs::start(&ctx, "download", &next()).unwrap();
        let id = string(&req["id"]);
        assert_eq!(req["phase"], "queued");
        assert!(matches!(reader.wait(&gui, true), Wake::Request));
        let first = jobs::claim(&ctx, id).unwrap().unwrap();
        assert!(jobs::claim(&ctx, id).unwrap().is_none());
        assert!(jobs::start(&ctx, "download", &next()).is_err());
        drop(gui.stdin.take());
        let begin = Instant::now();
        while matches!(reader.wait(&gui, true), Wake::Tick) {
            assert!(begin.elapsed() < Duration::from_secs(10), "模拟窗口未退出");
        }
        assert!(gui.wait().unwrap().success());
        assert!(matches!(reader.wait(&gui, true), Wake::Closed));
        assert_eq!(jobs::pending_update(&ctx).as_deref(), Some(id));
        drop(first);
        let resumed = jobs::claim(&ctx, id).unwrap().unwrap();
        assert!(
            resumed
                .run(&ctx, Some(json!({"version":"0.177.4-c1"})), |_, _| panic!(
                    "不能下载其他版本"
                ))
                .is_err()
        );
        assert_eq!(jobs::current(&ctx)["phase"], "changed");
        assert!(jobs::pending_update(&ctx).is_none());
    }

    #[test]
    fn simultaneous_close_keeps_confirmed_update_and_cancel_is_final() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = fixture(tmp.path());
        let reader = Receiver::listen(&ctx).unwrap();
        let mut gui = client();
        let req = jobs::start(&ctx, "download", &next()).unwrap();
        let id = string(&req["id"]);
        drop(gui.stdin.take());
        assert!(gui.wait().unwrap().success());
        assert!(matches!(reader.wait(&gui, true), Wake::Request));
        drop(reader);
        assert!(jobs::claim(&ctx, "unknown").unwrap().is_none());
        let task = jobs::claim(&ctx, id).unwrap().unwrap();
        let _ = jobs::cancel(&ctx, id).unwrap();
        assert!(
            !task
                .run(&ctx, Some(json!({"version":next()})), |_, _| true)
                .unwrap()
        );
        assert_eq!(jobs::current(&ctx)["phase"], "cancelled");
        assert!(jobs::pending_update(&ctx).is_none());
        assert!(jobs::claim(&ctx, id).unwrap().is_none());
    }

    #[test]
    fn missing_listener_survives_close_and_rechecks_cached_file() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = fixture(tmp.path());
        assert!(!notify(&ctx));
        let ver = next();
        save(
            ctx.store.join("studio-update-status.json"),
            &json!({"latest":ver}),
        )
        .unwrap();
        let request = jobs::maintenance(
            &ctx,
            "studio_upgrade",
            &json!({"version":ver,"accept":true}),
        )
        .unwrap();
        let id = string(&request["id"]).to_owned();
        assert_eq!(jobs::pending_update(&ctx), Some(id.clone()));
        let app = ctx.clone();
        drop(ctx);
        let target = app.store.join("studio-updates/release-123ABC");
        fs::create_dir_all(&target).unwrap();
        let name = format!("Codex-Studio-Setup-{ver}-x64.exe");
        let page = format!("https://github.com/qazplm1208-tech/codex-studio/releases/tag/v{ver}");
        let url = format!(
            "https://github.com/qazplm1208-tech/codex-studio/releases/download/v{ver}/{name}"
        );
        let mut f = fs::File::create(target.join(&name)).unwrap();
        f.write_all(b"only-a-fixture").unwrap();
        drop(f);
        let info = json!({"name":name,"page":page,"url":url,"version":ver,"size":14,"sha":crate::digest(b"only-a-fixture")});
        let resumed = jobs::claim(&app, &id).unwrap().unwrap();
        let mut matched = false;
        let started = resumed
            .run(&app, Some(info), |n, _| {
                matched |= n == 14;
                n != 14
            })
            .unwrap();
        assert!(matched && !started);
        assert_eq!(jobs::current(&app)["phase"], "cancelled");
    }
}
