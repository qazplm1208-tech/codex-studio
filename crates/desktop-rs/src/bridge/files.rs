//! 对话附件只从用户选择的文件或应用服务报告的图片读取，Markdown 文本不是文件授权。
use super::*;
use codex_studio_runtime::{guard, mkdir, plain, wide};
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::os::windows::process::CommandExt;
use std::path::{Component, Prefix};
use std::process::Command;
use windows_sys::Win32::UI::Shell::ShellExecuteW;

fn local_image(p: &Path) -> bool {
    matches!(p.components().next(),Some(Component::Prefix(a)) if matches!(a.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
        && p.is_absolute()
        && !p
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        && matches!(
            p.extension()
                .and_then(OsStr::to_str)
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
        )
        && p.parent().is_some_and(|dir| guard(dir).is_ok())
        && plain(p)
        && p.metadata().is_ok_and(|m| m.len() <= 64 * 1024 * 1024)
}
pub(super) fn trusted_images(msg: &app::Message, paths: &Paths) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if msg.kind == "userMessage" {
        for p in &msg.images {
            if out.len() >= 12 {
                break;
            }
            if local_image(p) {
                out.push(p.clone())
            }
        }
    } else if msg.kind == "imageGeneration" {
        let p = Path::new(&msg.text);
        if p.starts_with(paths.home.join("generated_images")) && local_image(p) {
            out.push(p.to_owned());
        }
    }
    out
}
fn clipboard_image(root: &Path) -> Result<PathBuf, String> {
    use image::ImageEncoder;
    let mut clipboard = arboard::Clipboard::new().map_err(|_| "剪贴板被占用，请稍后重试。")?;
    let img = clipboard
        .get_image()
        .map_err(|_| "剪贴板中没有可读取的图片。")?;
    let n = img
        .width
        .checked_mul(img.height)
        .filter(|n| *n > 0 && *n <= 32_000_000)
        .ok_or("图片像素数量超出限制。")?;
    if img.bytes.len() != n * 4 {
        return Err("图片数据长度不正确。".into());
    }
    let dir = root.join("custom-ui/attachments");
    mkdir(&dir)?;
    let p = dir.join(format!("paste-{}.png", uuid::Uuid::new_v4().simple()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&p)
        .map_err(|_| "无法保存粘贴的图片。")?;
    image::codecs::png::PngEncoder::new(&mut file)
        .write_image(
            &img.bytes,
            img.width as u32,
            img.height as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|_| "无法将剪贴板转换为 PNG。")?;
    file.sync_data().map_err(|_| "不能完成图片写入。")?;
    Ok(p)
}
impl Host {
    pub(super) fn attach_to_origin(&mut self, owner: String, files: Vec<PathBuf>) {
        if self.core.selected.key() == owner {
            self.core.attachments(files);
            return;
        }
        // 异步文件选择与粘贴完成时可能已切换会话，不能误投到当前草稿。
        let old = self.core.drafts.entry(owner).or_default();
        for p in files {
            if old.files.len() < 20 && p.is_file() && p.is_absolute() && !old.files.contains(&p) {
                old.files.push(p)
            }
        }
        self.core.toast("附件已放回原会话的草稿。");
    }
    pub(super) fn paste_image(&mut self) {
        let owner = self.core.selected.key();
        let store = self.core.paths.store.clone();
        self.background(move || ResultEvent::Image(owner, clipboard_image(&store)));
    }
    pub(super) fn open_image(&mut self, d: &Data, p: PathBuf) {
        if !(self.core.draft.files.contains(&p) || d.messages.iter().any(|m| m.images.contains(&p)))
            || !local_image(&p)
        {
            self.core.toast("图片不在当前附件列表内，或已被移动。");
            return;
        }
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                wide("open").as_ptr(),
                wide(&p).as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        if (rc as isize) <= 32 {
            self.core.toast("无法打开图片。")
        }
    }
    pub(super) fn pick(&mut self, folder: bool) {
        let cwd = self.core.selected.cwd.clone();
        let owner = self.core.selected.key();
        self.background(move || {
            let mut picker = rfd::FileDialog::new();
            if !cwd.is_empty() && Path::new(&cwd).is_dir() {
                picker = picker.set_directory(cwd)
            }
            if folder {
                if let Some(p) = picker.set_title("选择项目文件夹").pick_folder() {
                    return ResultEvent::Folder(p);
                }
            } else if let Some(entries) = picker.set_title("添加文件或图片").pick_files() {
                return ResultEvent::Files(owner, entries);
            }
            ResultEvent::Done(String::new())
        });
    }
    pub(super) fn open_folder(&mut self, terminal: bool) {
        let cwd = PathBuf::from(&self.core.selected.cwd);
        if !cwd.is_absolute() || !cwd.is_dir() {
            self.core.toast("请先选择项目或会话工作目录。");
            return;
        }
        if !terminal {
            jobs::open_dir(&cwd);
            return;
        }
        let Some(dir) = std::env::var_os("SystemRoot") else {
            return;
        };
        let shell = Path::new(&dir).join("System32/WindowsPowerShell/v1.0/powershell.exe");
        if !plain(&shell)
            || Command::new(&shell)
                .arg("-NoProfile")
                .current_dir(cwd)
                .creation_flags(windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE)
                .spawn()
                .is_err()
        {
            self.core.toast("无法打开当前目录的终端。")
        }
    }
}

fn matches_in(root: &Path, query: &str) -> Result<V, String> {
    let query = query.trim().to_lowercase().replace('\\', "/");
    if query.is_empty() || query.len() > 180 || !root.is_dir() || guard(root).is_err() {
        return Err("请在打开的本地项目内输入文件名。".into());
    }
    let mut stack = vec![root.to_owned()];
    let mut found = Vec::new();
    let mut seen = 0;
    let start = Instant::now();
    while let Some(path) = stack.pop() {
        if guard(&path).is_err() {
            continue;
        }
        let Ok(items) = std::fs::read_dir(path) else {
            continue;
        };
        for f in items.flatten() {
            use std::os::windows::fs::MetadataExt;
            seen += 1;
            if seen > 30000 || found.len() >= 100 || start.elapsed() > Duration::from_secs(3) {
                return Ok(json!({"items":found,"partial":true}));
            }
            let p = f.path();
            let Ok(meta) = p.symlink_metadata() else {
                continue;
            };
            if meta.file_attributes() & 1024 != 0 {
                continue;
            }
            let file = f.file_name();
            if meta.is_dir() {
                if !matches!(
                    file.to_str(),
                    Some(
                        ".git"
                            | "target"
                            | "node_modules"
                            | ".svn"
                            | ".hg"
                            | ".codex"
                            | ".venv"
                            | "__pycache__"
                    )
                ) {
                    stack.push(p)
                }
            } else if meta.is_file()
                && let Ok(relative) = p.strip_prefix(root)
                && let Some(name) = relative.to_str()
                && name.to_lowercase().replace('\\', "/").contains(&query)
            {
                found.push(name.to_owned())
            }
        }
    }
    Ok(json!({"items":found,"partial":false}))
}
impl Host {
    pub(super) fn workspace_search(&mut self, query: &str) {
        let root = PathBuf::from(&self.core.selected.cwd);
        let query = query.to_owned();
        self.go("workspace");
        let generation = self.generation;
        self.background(move || ResultEvent::Page {
            generation,
            name: "workspace".into(),
            result: matches_in(&root, &query),
        })
    }
    pub(super) fn attach_found(&mut self, key: &str) {
        let Some(name) = key
            .parse::<usize>()
            .ok()
            .and_then(|n| self.dynamic["items"].get(n))
            .and_then(V::as_str)
        else {
            return;
        };
        let folder = Path::new(&self.core.selected.cwd);
        let path = folder.join(name);
        if path.starts_with(folder)
            && !Path::new(name).is_absolute()
            && Path::new(name)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
            && path.parent().is_some_and(|p| guard(p).is_ok())
            && plain(&path)
        {
            self.core.attachments(vec![path]);
            self.go("")
        }
    }
    pub(super) fn ask_binding(&mut self, tail: &str) {
        let Some((index, kind)) = tail.split_once(':') else {
            return;
        };
        let Some(item) = index
            .parse::<usize>()
            .ok()
            .and_then(|n| self.dynamic["options"].get(n))
        else {
            return;
        };
        let code = string(&self.dynamic["chosen"]);
        if code.is_empty() || !matches!(kind, "ro" | "rw") {
            return;
        }
        let write = kind == "rw";
        let msg = format!(
            "{} · {}\n只授权这个窗口。{}读取结果会进入当前请求会话。权限最长 10 分钟，可以随时撤销。",
            string(&item["program"]),
            string(&item["title"]),
            if write {
                "允许填写、选择和点击。"
            } else {
                "只读。"
            }
        );
        let payload = json!({"code":code,"target":item["target"],"interact":write,"accept":true});
        self.question(
            Dialog::Operation("studio_bind", payload),
            "确认指定窗口",
            &msg,
            if write {
                "允许交互"
            } else {
                "只读授权"
            },
            vec![],
        );
    }
}
