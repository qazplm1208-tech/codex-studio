//! 原生消息循环。文本输入交给系统编辑控件，后台唤醒合并后再拉一次事件。
//! 窗口过程可能被系统同步重入；只有最外层消息可写应用状态。
use super::{
    api::{Action, Backend, MSG_WAKE, Wake},
    history::History,
    paint::{Canvas, Color, Point},
    render::{self, Palette},
    state::*,
};
use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    mem::size_of,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::Instant,
};
use windows::Win32::{
    Foundation::{
        COLORREF, GlobalFree, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    },
    Graphics::Gdi::*,
    System::{
        Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        DataExchange::*,
        LibraryLoader::GetModuleHandleW,
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
    },
    UI::{
        Controls::{EM_SETLIMITTEXT, EM_SETMARGINS, EM_SETSEL, WM_MOUSELEAVE},
        HiDpi::*,
        Input::{
            Ime::{GCS_COMPSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext},
            KeyboardAndMouse::*,
        },
        Shell::{
            DefSubclassProc, DragAcceptFiles, DragFinish, DragQueryFileW, HDROP,
            RemoveWindowSubclass, SetWindowSubclass,
        },
        WindowsAndMessaging::*,
    },
};
use windows::core::{PCWSTR, w};
const TICK: usize = 1;
const TIP: usize = 2;
const REFRESH: usize = 3;
const QUERY: usize = 4;
const FOLLOW: usize = 5;
const ALERT: usize = 6;
const CHAR_TO_EDIT: u32 = WM_APP + 40;
const FIRE_CLOSE: u32 = WM_APP + 41;
const FIRST_RENDER: u32 = WM_APP + 42;
const DRAW_FAIL: u32 = WM_APP + 43;
const SIZE_CHANGED: u32 = WM_APP + 44;

thread_local! {
    static WINDOW: RefCell<Option<App>>=const{RefCell::new(None)};
    static EDIT_BRUSH:Cell<(isize,u32,u32)>=const{Cell::new((0,0,0))};
    static IME_BUSY:Cell<bool>=const{Cell::new(false)};
    static COMPOSER:Cell<isize>=const{Cell::new(0)};
    static INSERT_BREAK:Cell<bool>=const{Cell::new(false)};
}
fn update(h: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}
fn msg(h: HWND, n: u32, a: usize, b: isize) -> isize {
    unsafe { SendMessageW(h, n, Some(WPARAM(a)), Some(LPARAM(b))).0 }
}
fn later(h: HWND, n: u32, w: usize, l: isize) {
    unsafe {
        let _ = PostMessageW(Some(h), n, WPARAM(w), LPARAM(l));
    }
}
fn clock(h: HWND, id: usize, delay: u32) {
    unsafe {
        SetTimer(Some(h), id, delay, None);
    }
}
fn disarm(h: HWND, id: usize) {
    unsafe {
        let _ = KillTimer(Some(h), id);
    }
}
fn vkey(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0 as i32) < 0 }
}
fn point(lp: LPARAM) -> Point {
    ((lp.0 as i16) as f32, ((lp.0 >> 16) as i16) as f32)
}
fn rgb(c: Color) -> COLORREF {
    COLORREF((c & 255) << 16 | (c & 0xff00) | ((c >> 16) & 255))
}
fn current_dark() -> bool {
    let mut n = 1u32;
    let mut len = 4u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut n as *mut u32).cast()),
            Some(&mut len),
        )
        .is_ok()
            && n == 0
    }
}
fn clipboard_text(hwnd: HWND, text: &str) -> bool {
    if text.is_empty() || text.len() > 16 * 1024 * 1024 {
        return false;
    }
    let v: Vec<_> = text.encode_utf16().chain([0]).collect();
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let mut ok = false;
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2) {
            let ptr = GlobalLock(mem);
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(v.as_ptr(), ptr.cast::<u16>(), v.len());
                let _ = GlobalUnlock(mem);
                if EmptyClipboard().is_ok() {
                    ok = SetClipboardData(13, Some(HANDLE(mem.0))).is_ok()
                }
            }
            if !ok {
                let _ = GlobalFree(Some(mem));
            }
        }
        let _ = CloseClipboard();
        ok
    }
}
fn paths(drop: HDROP) -> Vec<PathBuf> {
    let mut items = vec![];
    unsafe {
        for i in 0..DragQueryFileW(drop, u32::MAX, None).min(24) {
            let size = DragQueryFileW(drop, i, None);
            if !(1..32767).contains(&size) {
                continue;
            }
            let mut buffer = vec![0u16; size as usize + 1];
            let n = DragQueryFileW(drop, i, Some(&mut buffer)) as usize;
            if n == size as usize {
                let path = PathBuf::from(OsString::from_wide(&buffer[..n]));
                if path.is_absolute() {
                    items.push(path)
                }
            }
        }
    }
    items
}
fn has_image() -> bool {
    unsafe {
        let png = RegisterClipboardFormatW(w!("PNG"));
        [2, 8, 17, png]
            .into_iter()
            .any(|n| n != 0 && IsClipboardFormatAvailable(n).is_ok())
    }
}
fn pasted_files(hwnd: HWND) -> Vec<PathBuf> {
    unsafe {
        if IsClipboardFormatAvailable(15).is_err() || OpenClipboard(Some(hwnd)).is_err() {
            return vec![];
        }
        let picked = GetClipboardData(15)
            .ok()
            .map(|f| paths(HDROP(f.0)))
            .unwrap_or_default();
        let _ = CloseClipboard();
        picked
    }
}

// 组合输入中的回车和 Esc 交给输入法，不把选词用的回车当作发送。
unsafe extern "system" fn edit_hook(
    h: HWND,
    id: u32,
    w: WPARAM,
    l: LPARAM,
    sub: usize,
    _data: usize,
) -> LRESULT {
    match id {
        WM_CHAR if matches!(w.0, 10 | 13) && h.0 as isize == COMPOSER.get() => {
            // Enter 由外层提交。输入法、辅助技术可能再发独立的 CR/LF，不允许污染待确认的草稿。
            if !INSERT_BREAK.replace(false) {
                return LRESULT(0);
            }
        }
        WM_IME_STARTCOMPOSITION => IME_BUSY.set(true),
        WM_IME_ENDCOMPOSITION | WM_KILLFOCUS => IME_BUSY.set(false),
        WM_NCDESTROY => unsafe {
            let _ = RemoveWindowSubclass(h, Some(edit_hook), sub);
        },
        _ => {}
    }
    unsafe { DefSubclassProc(h, id, w, l) }
}
fn composing(h: HWND) -> bool {
    if IME_BUSY.get() {
        return true;
    }
    unsafe {
        let ime = ImmGetContext(h);
        if ime.is_invalid() {
            return false;
        }
        let result = ImmGetCompositionStringW(ime, GCS_COMPSTR, None, 0) > 0;
        let _ = ImmReleaseContext(h, ime);
        result
    }
}
struct Edit {
    normal: HWND,
    secret: HWND,
    shown: Option<HWND>,
    active: Input,
    brush: HBRUSH,
    brush_color: Color,
    foreground: Color,
    font: HFONT,
    font_dpi: u32,
    last: Option<[i32; 4]>,
    value: String,
}
impl Edit {
    fn make(host: HWND, instance: HINSTANCE) -> Result<Self, String> {
        let create = |id: usize, flags: i32| unsafe {
            let h = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WS_TABSTOP | WINDOW_STYLE(flags as u32),
                0,
                0,
                32,
                22,
                Some(host),
                Some(HMENU(id as _)),
                Some(instance),
                None,
            )
            .map_err(|_| "无法创建系统输入框。")?;
            msg(
                h,
                EM_SETLIMITTEXT,
                if flags & ES_PASSWORD != 0 {
                    8192
                } else {
                    300000
                },
                0,
            );
            if !SetWindowSubclass(h, Some(edit_hook), id, 0).as_bool() {
                return Err("无法初始化系统输入法支持。".into());
            }
            Ok::<HWND, String>(h)
        };
        let normal = create(101, ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN)?;
        let secret = create(102, ES_PASSWORD | ES_AUTOHSCROLL)?;
        Ok(Self {
            normal,
            secret,
            shown: None,
            active: Input::None,
            brush: HBRUSH::default(),
            brush_color: u32::MAX,
            foreground: 0,
            font: HFONT::default(),
            font_dpi: 0,
            last: None,
            value: String::new(),
        })
    }
    fn palette(&mut self, bg: u32, fg: u32, dpi: u32) {
        unsafe {
            if self.brush_color != bg || self.foreground != fg {
                let fresh = CreateSolidBrush(rgb(bg));
                if !fresh.is_invalid() {
                    let previous = std::mem::replace(&mut self.brush, fresh);
                    self.brush_color = bg;
                    self.foreground = fg;
                    EDIT_BRUSH.set((fresh.0 as isize, bg, fg));
                    if !previous.is_invalid() {
                        let _ = DeleteObject(previous.into());
                    }
                }
            }
            if dpi != self.font_dpi {
                let font = CreateFontW(
                    -(14. * dpi as f32 / 96.).round() as i32,
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    0,
                    w!("Segoe UI"),
                );
                if !font.is_invalid() {
                    let old = std::mem::replace(&mut self.font, font);
                    self.font_dpi = dpi;
                    for h in [self.normal, self.secret] {
                        msg(h, WM_SETFONT, font.0 as usize, 0);
                        msg(h, EM_SETMARGINS, 3, 0);
                    }
                    if !old.is_invalid() {
                        let _ = DeleteObject(old.into());
                    }
                }
            }
        }
    }
    fn content(&self) -> String {
        let Some(h) = self.shown else {
            return String::new();
        };
        unsafe {
            let n = GetWindowTextLengthW(h).clamp(0, 300000) as usize;
            let mut v = vec![0u16; n + 1];
            let used = GetWindowTextW(h, &mut v) as usize;
            String::from_utf16_lossy(&v[..used])
                .replace("\r\n", "\n")
                .replace('\r', "\n")
        }
    }
    fn hide(&mut self, host: HWND) {
        COMPOSER.set(0);
        INSERT_BREAK.set(false);
        if let Some(h) = self.shown.take() {
            unsafe {
                if GetFocus() == h {
                    let _ = SetFocus(Some(host));
                }
                let _ = ShowWindow(h, SW_HIDE);
                if h == self.secret {
                    let _ = SetWindowTextW(h, w!(""));
                }
            }
        }
        self.active = Input::None;
        self.last = None;
        self.value.clear();
    }
    fn sync(&mut self, host: HWND, s: &State, f: &Frame, dpi: u32) {
        let Some(r) = f.edit else {
            self.hide(host);
            return;
        };
        let scale = dpi as f32 / 96.;
        let palette = Palette::new(s.dark());
        self.palette(f.editor_fill.unwrap_or(palette.card), palette.primary, dpi);
        let h = if f.secret { self.secret } else { self.normal };
        let change = self.shown != Some(h) || self.active != s.input;
        if change {
            self.hide(host);
            self.shown = Some(h);
            self.active = s.input;
        }
        COMPOSER.set(if s.input == Input::Composer {
            h.0 as isize
        } else {
            0
        });
        let value = s.input_value();
        unsafe {
            if change || (self.value != value && !composing(h)) {
                self.value = value.to_string();
                let utf: Vec<_> = value
                    .replace('\0', "")
                    .replace('\n', "\r\n")
                    .encode_utf16()
                    .chain([0])
                    .collect();
                let _ = SetWindowTextW(h, PCWSTR(utf.as_ptr()));
                msg(h, EM_SETSEL, utf.len().saturating_sub(1), -1);
            }
            let pos = [r.x, r.y + 1., r.w, (r.h - 1.).max(18.)].map(|n| (n * scale).round() as i32);
            if change || self.last != Some(pos) {
                self.last = Some(pos);
                let _ = SetWindowPos(
                    h,
                    None,
                    pos[0],
                    pos[1],
                    pos[2],
                    pos[3],
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            if change {
                let _ = SetFocus(Some(h));
            }
        }
    }
}
impl Drop for Edit {
    fn drop(&mut self) {
        EDIT_BRUSH.set((0, 0, 0));
        unsafe {
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font.into());
            }
            if !self.brush.is_invalid() {
                let _ = DeleteObject(self.brush.into());
            }
        }
    }
}

struct App {
    hwnd: HWND,
    backend: Box<dyn Backend>,
    s: State,
    frame: Frame,
    layout: Layout,
    history: History,
    canvas: Option<Canvas>,
    edit: Edit,
    wake: Wake,
    last_poll: Instant,
    last_visible: bool,
    tracking: bool,
    retry: bool,
    slider_pending: Option<String>,
}
impl App {
    fn dpi(&self) -> u32 {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        ((dpi as f32 * self.s.zoom).round() as u32).max(65)
    }
    fn mouse_point(&self, lp: LPARAM) -> Point {
        let (x, y) = point(lp);
        let z = self.layout.scale.max(0.1);
        (x / z, y / z)
    }
    fn hover_window(&self, x: f32, y: f32) -> Option<&Hot> {
        self.frame.hit((x, y))
    }
    fn redraw(&self) {
        if self.last_visible {
            update(self.hwnd)
        }
    }
    fn set_input(&mut self, kind: Input) {
        if self.s.input != kind {
            self.edit.hide(self.hwnd);
            self.s.input = kind;
        }
        if kind == Input::None {
            self.edit.hide(self.hwnd);
        }
    }
    fn refresh(&mut self, force: bool) {
        self.last_poll = Instant::now();
        let old = self.s.current.clone();
        let id = self.s.prompt_id.clone();
        let layer = self.s.sheet_title.clone();
        let was_light = self.s.data.light;
        let changed = self.backend.poll(&mut self.s.data);
        if self.s.data.light && !was_light {
            self.history.reset();
        }
        let local = self.s.sync() | self.history.poll();
        if old != self.s.current {
            self.history.reset();
            self.set_input(Input::None);
        }
        if self.s.data.prompt.is_some() || self.s.data.sheet.is_some() {
            self.s.selection = None;
        }
        if id != self.s.prompt_id || layer != self.s.sheet_title || old != self.s.current {
            self.set_input(Input::None);
            self.s.pressed = None;
        }
        if self.s.data.quit {
            later(self.hwnd, FIRE_CLOSE, 0, 0);
            return;
        }
        if changed || local || force {
            if self.s.toast.is_some() {
                clock(self.hwnd, ALERT, 3250)
            }
            self.redraw()
        }
    }
    fn fire(&mut self, event: Action) {
        self.backend.action(event, &mut self.s.data);
        self.refresh(true);
    }
    fn paint(&mut self, dc: HDC, printing: bool) {
        let dpi = self.dpi();
        let k = dpi as f32 / 96.;
        let mut view = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut view) }.is_err()
            || view.right < 2
            || view.bottom < 2
        {
            return;
        }
        self.s.maximized = unsafe { IsZoomed(self.hwnd).as_bool() };
        let mut layout = Layout::make(
            (view.right as f32 / k).max(280.),
            (view.bottom as f32 / k).max(250.),
            k,
            &self.s,
        );
        if self.canvas.is_none() {
            self.canvas = Canvas::new().ok()
        }
        let Some(canvas) = self.canvas.as_ref() else {
            later(self.hwnd, DRAW_FAIL, 0, 0);
            return;
        };
        canvas.compact(self.s.data.light);
        layout.fit_model(canvas, &self.s);
        if canvas
            .begin(dc, &view, dpi, Palette::new(self.s.dark()).rail)
            .is_err()
        {
            later(self.hwnd, DRAW_FAIL, 0, 0);
            return;
        }
        let frame = render::compose(canvas, &self.s, layout, &mut self.history);
        if canvas.finish().is_err() {
            later(self.hwnd, DRAW_FAIL, 0, 0);
            return;
        }
        self.retry = false;
        self.history.finish(&mut self.s.history);
        if self.s.selection.as_ref().is_some_and(|sel| {
            frame
                .runs
                .get(sel.start.0)
                .is_none_or(|r| r.para.source != sel.source)
        }) {
            self.s.selection = None;
            self.redraw();
        }
        self.layout = layout;
        let adjust = self.s.sheet_scroll > frame.sheet_max + 0.2
            || self.s.rail_scroll > frame.rail_max + 0.2
            || self.s.modal_scroll > frame.modal_max + 0.2
            || self.s.popup_scroll > frame.popup_max + 0.2;
        self.s.sheet_scroll = self.s.sheet_scroll.min(frame.sheet_max);
        self.s.rail_scroll = self.s.rail_scroll.min(frame.rail_max);
        self.s.modal_scroll = self.s.modal_scroll.min(frame.modal_max);
        self.s.popup_scroll = self.s.popup_scroll.min(frame.popup_max);
        self.edit.sync(self.hwnd, &self.s, &frame, dpi);
        self.frame = frame;
        if adjust {
            self.redraw()
        }
        if !self.s.first_paint && !printing {
            self.s.first_paint = true;
            later(self.hwnd, FIRST_RENDER, 0, 0);
        }
        if printing && let (Some(active), Some([x, y, _, _])) = (self.edit.shown, self.edit.last) {
            unsafe {
                let saved = SaveDC(dc);
                let _ = SetViewportOrgEx(dc, x, y, None);
                msg(active, WM_PRINTCLIENT, dc.0 as usize, 0xC);
                let _ = RestoreDC(dc, saved);
            }
        }
    }
    fn edit_changed(&mut self) {
        if self.edit.shown.is_none() {
            return;
        }
        let text = self.edit.content();
        if self.edit.value == text {
            return;
        }
        self.edit.value.clone_from(&text);
        match self.s.input {
            Input::Composer => {
                self.s.data.draft = text;
                self.backend.action(Action::Edited, &mut self.s.data);
            }
            Input::Search => {
                self.s.filter = text;
                self.s.popup_scroll = 0.;
                clock(self.hwnd, QUERY, 150);
            }
            Input::Answer(i) => {
                if let Some(q) = self.s.data.prompt.as_ref().and_then(|p| p.questions.get(i)) {
                    self.s.answers.insert(q.id.clone(), text);
                }
            }
            Input::None => {}
        }
        self.redraw();
    }
    fn clear_menu(&mut self) {
        if self.s.menu != Menu::None {
            self.s.menu = Menu::None;
            if self.s.input == Input::Search {
                self.set_input(Input::None)
            }
            self.s.popup_scroll = 0.;
            self.s.clear_hover();
        }
    }
    fn notice(&mut self, text: &str) {
        self.s.message(text);
        clock(self.hwnd, ALERT, 3250);
        self.redraw()
    }
    fn write_clip(&mut self, text: &str) {
        let ok = clipboard_text(self.hwnd, text);
        self.notice(if ok {
            "已复制"
        } else {
            "无法写入剪贴板，请重试。"
        });
    }
    fn activate(&mut self, target: Target) {
        let s = &mut self.s;
        s.clear_hover();
        match target {
            Target::Quiet | Target::Plot | Target::ResizeRail => return,
            Target::Dismiss => {
                if s.data.prompt.is_some() {
                    return;
                }
                if s.menu == Menu::None {
                    s.show_narrow = false;
                }
                self.clear_menu();
                self.set_input(Input::None);
            }
            Target::Fire(action) => {
                let open = match (&action, s.menu) {
                    (Action::Effort(_), Menu::Effort)
                    | (Action::Speed(_), Menu::Speed)
                    | (Action::Model(_), Menu::Model) => Menu::Effort,
                    _ => Menu::None,
                };
                if matches!(
                    action,
                    Action::Select(_)
                        | Action::New
                        | Action::Settings
                        | Action::Project(_)
                        | Action::ChooseFolder
                ) {
                    s.show_narrow = false;
                }
                let focus_after =
                    matches!(action, Action::New | Action::Submit) && s.input == Input::Composer;
                if !focus_after {
                    self.set_input(Input::None)
                }
                self.s.menu = open;
                self.s.popup_scroll = 0.;
                self.fire(action);
            }
            Target::Popup(menu) => {
                if menu == Menu::Search {
                    s.filter.clear();
                    s.data.search_results.clear()
                }
                s.open(menu);
                let focus = if s.menu == Menu::Search {
                    Input::Search
                } else {
                    Input::None
                };
                self.set_input(focus);
            }
            Target::ThreadMenu(id) => {
                s.selected_thread = id;
                s.menu_origin = s.cursor;
                self.set_input(Input::None);
                self.s.open(Menu::Thread);
            }
            Target::Text(which) => {
                if which == Input::Composer {
                    self.clear_menu()
                }
                if let Input::Answer(n) = which {
                    self.reveal_question(n)
                }
                self.set_input(which);
            }
            Target::Tool(id) | Target::Expand(id) => {
                let load = s.data.messages.iter().any(|m| m.id == id && m.expandable);
                if !s.expanded.remove(&id) || load {
                    s.expanded.insert(id.clone());
                    if load {
                        self.fire(Action::Expand(id));
                    }
                }
            }
            Target::TextLimit(id, part) => {
                s.unfolded.insert(id.clone(), part);
                if let Some(i) = s.data.messages.iter().position(|m| m.id == id) {
                    s.history.jump = Some(i);
                    s.history.at_end = false;
                }
            }
            Target::CopyBlock(raw) => self.write_clip(&raw),
            Target::Web(url) => {
                if super::history::safe_href(&url) {
                    let wide = url.encode_utf16().chain([0]).collect::<Vec<_>>();
                    let value = unsafe {
                        windows::Win32::UI::Shell::ShellExecuteW(
                            Some(self.hwnd),
                            w!("open"),
                            PCWSTR(wide.as_ptr()),
                            None,
                            None,
                            SW_SHOWNORMAL,
                        )
                    };
                    if value.0 as isize <= 32 {
                        self.notice("无法在默认浏览器中打开此链接。")
                    }
                }
            }
            Target::ToggleProjects => s.projects = !s.projects,
            Target::ToggleRecents => s.recents = !s.recents,
            Target::Respond(id, accept) => {
                let Some(prompt) = &s.data.prompt else { return };
                if prompt.id != id {
                    return;
                }
                if accept && !s.complete() {
                    return;
                }
                let answers = if accept {
                    prompt
                        .questions
                        .iter()
                        .filter_map(|q| s.answers.get(&q.id).map(|a| (q.id.clone(), a.clone())))
                        .collect()
                } else {
                    vec![]
                };
                self.set_input(Input::None);
                self.fire(Action::Respond {
                    id,
                    accepted: accept,
                    answers,
                });
            }
            Target::Answer(id, value) => {
                s.answers.insert(id, value);
                self.set_input(Input::None)
            }
            Target::CopySelected => {
                let selected = s
                    .selection
                    .as_ref()
                    .map(|v| v.plain(&self.frame.runs))
                    .unwrap_or_default();
                self.clear_menu();
                if !selected.is_empty() {
                    self.write_clip(&selected)
                }
            }
            Target::Copy(i, a, b) => {
                self.clear_menu();
                let s = &self.s;
                if let Some(text) = s.data.messages.get(i).and_then(|m| m.text.get(a..b)) {
                    let copied = clipboard_text(self.hwnd, text);
                    self.notice(if copied {
                        "已复制"
                    } else {
                        "无法复制，请重试。"
                    })
                }
            }
            Target::Image(i, j) => {
                if let Some(file) = s
                    .data
                    .messages
                    .get(i)
                    .and_then(|m| m.images.get(j))
                    .cloned()
                {
                    self.fire(Action::OpenImage(file));
                }
            }
            Target::Rail => {
                if self.layout.narrow {
                    s.show_narrow = !s.show_narrow;
                    s.data.folded = false;
                } else {
                    let width = self.layout.rail.max(s.data.rail_width);
                    let folded = !s.data.folded;
                    let width = if width >= 190. { width } else { 260. };
                    s.data.folded = folded;
                    s.data.rail_width = width;
                    self.fire(Action::Rail { folded, width });
                }
                self.clear_menu();
                self.set_input(Input::None);
            }
            Target::CloseSheet => {
                self.clear_menu();
                self.set_input(Input::None);
                self.fire(Action::CloseSheet)
            }
            Target::SheetButton(id) => {
                self.set_input(Input::None);
                self.fire(Action::Command(id))
            }
            Target::Minimize => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Target::Maximize => unsafe {
                let _ = ShowWindow(
                    self.hwnd,
                    if s.maximized { SW_RESTORE } else { SW_MAXIMIZE },
                );
            },
            Target::Jump(i) => {
                s.history.jump = Some(i);
                s.history.at_end = false;
            }
            Target::ReturnBottom => s.history.reset(),
            Target::Zoom(step) => {
                s.zoom = if step == 0 {
                    1.
                } else {
                    (s.zoom + 0.1 * step as f32).clamp(0.75, 1.50)
                };
                self.history.reset();
                self.clear_menu();
            }
            Target::Paste | Target::SelectAll => {
                let paste = target == Target::Paste;
                self.clear_menu();
                let _ = self.paste_or_select(paste);
            }
            Target::Slider | Target::Scroll(_) | Target::SelectText(_) => {}
        }
        self.redraw();
    }
    fn paste_or_select(&mut self, paste: bool) -> bool {
        if self.s.data.prompt.is_some()
            || self.s.data.sheet.is_some()
            || self.s.input == Input::Search
        {
            return false;
        }
        if paste {
            let files = pasted_files(self.hwnd);
            if !files.is_empty() {
                self.fire(Action::DropFiles(files));
                return true;
            }
            if has_image() {
                self.fire(Action::PasteImage);
                return true;
            }
        }
        if self.s.input == Input::Composer && self.edit.shown.is_some() {
            return false;
        }
        self.set_input(Input::Composer);
        self.redraw();
        later(
            self.hwnd,
            CHAR_TO_EDIT,
            if paste {
                WM_PASTE as usize
            } else {
                EM_SETSEL as usize
            },
            0,
        );
        true
    }
    fn reveal_question(&mut self, i: usize) {
        if let Some(r) = self.frame.answers.get(i) {
            let v = self.frame.modal_view;
            let dy = if r.y < v.y {
                r.y - v.y - 3.
            } else if r.bottom() > v.bottom() {
                r.bottom() - v.bottom() + 3.
            } else {
                0.
            };
            self.s.modal_scroll = (self.s.modal_scroll + dy).clamp(0., self.frame.modal_max);
        }
    }
    fn key(&mut self, key: u32) -> bool {
        let ctrl = vkey(VK_CONTROL);
        let shift = vkey(VK_SHIFT);
        let alt = vkey(VK_MENU);
        INSERT_BREAK.set(false);
        if key == VK_PROCESSKEY.0 as u32 || self.edit.shown.is_some_and(composing) {
            return false;
        }
        if key == VK_ESCAPE.0 as u32 {
            if self.s.data.listening {
                self.fire(Action::CancelVoice)
            } else if self.s.data.prompt.is_some() {
                self.set_input(Input::None);
                self.redraw()
            } else if self.s.menu != Menu::None || self.s.show_narrow {
                self.activate(Target::Dismiss)
            } else if self.s.data.sheet.is_some() {
                self.activate(Target::CloseSheet)
            } else {
                self.set_input(Input::None);
                self.redraw()
            }
            return true;
        }
        if let Some(prompt) = &self.s.data.prompt {
            if key == 9 && !prompt.questions.is_empty() {
                let n = prompt.questions.len();
                let i = match self.s.input {
                    Input::Answer(i) => {
                        if shift {
                            (i + n - 1) % n
                        } else {
                            (i + 1) % n
                        }
                    }
                    _ => {
                        if shift {
                            n - 1
                        } else {
                            0
                        }
                    }
                };
                self.reveal_question(i);
                self.set_input(Input::Answer(i));
                self.redraw();
                return true;
            }
            if matches!(key, 33 | 34) || (matches!(key, 35 | 36) && self.edit.shown.is_none()) {
                let v = self.frame.modal_view;
                let p = self.s.modal_scroll;
                self.s.modal_scroll = match key {
                    33 => p - v.h * 0.8,
                    34 => p + v.h * 0.8,
                    35 => self.frame.modal_max,
                    _ => 0.,
                }
                .clamp(0., self.frame.modal_max);
                self.redraw();
                return true;
            }
            return false;
        }
        if self.s.data.sheet.is_some() && matches!(key, 33..=36) && self.s.menu == Menu::None {
            let h = self.frame.sheet_view.h;
            let p = self.s.sheet_scroll;
            self.s.sheet_scroll = match key {
                33 => p - h * 0.8,
                34 => p + h * 0.8,
                35 => self.frame.sheet_max,
                _ => 0.,
            }
            .clamp(0., self.frame.sheet_max);
            self.redraw();
            return true;
        }
        if self.s.input == Input::Search {
            if key == 13 {
                let hits = if self.s.filter.is_empty() {
                    &self.s.data.threads
                } else {
                    &self.s.data.search_results
                };
                if let Some(h) = hits.first() {
                    self.activate(Target::Fire(Action::Select(h.id.clone())))
                }
                return true;
            }
            return false;
        }
        if ctrl && key == 67 && self.edit.shown.is_none() && self.s.selection.is_some() {
            self.activate(Target::CopySelected);
            return true;
        }
        if ctrl && key == 86 {
            return self.paste_or_select(true);
        }
        if let Some(h) = self.edit.shown
            && self.s.input == Input::Composer
            && key == 13
        {
            if shift {
                INSERT_BREAK.set(true);
                return false;
            }
            self.edit_changed();
            if !self.s.data.draft.trim().is_empty() || !self.s.data.files.is_empty() {
                let was_busy = self.s.data.busy;
                self.fire(Action::Submit);
                // 在首条发送进入等待期间保留原稿；直接开始下一条时替换选区。
                // 实际清空由后端按提交快照核对，不能根据 busy 猜测提交是否成功。
                if !was_busy
                    && self.s.data.busy
                    && self.edit.shown == Some(h)
                    && !self.s.data.draft.is_empty()
                {
                    msg(h, EM_SETSEL, 0, -1);
                }
            }
            return true;
        }
        if self.s.menu == Menu::Effort {
            if matches!(key, 37..=40) {
                let list = visible_choices(&self.s.data).collect::<Vec<_>>();
                if !list.is_empty() {
                    let index = list
                        .iter()
                        .position(|x| x.id == self.s.data.effort)
                        .unwrap_or(0);
                    let next = if key == 37 || key == 40 {
                        index.saturating_sub(1)
                    } else {
                        (index + 1).min(list.len() - 1)
                    };
                    let id = list[next].id.clone();
                    self.fire(Action::Effort(id));
                }
                return true;
            }
        }
        let hit = if ctrl && !alt {
            match key {
                78 => Some(Target::Fire(Action::New)),
                75 => Some(Target::Popup(Menu::Search)),
                70 if shift => Some(Target::Fire(Action::Command("workspace-search".into()))),
                66 => Some(Target::Rail),
                68 if shift => Some(Target::Fire(Action::Voice)),
                188 => Some(Target::Fire(Action::Settings)),
                187 | 107 => Some(Target::Zoom(1)),
                189 | 109 => Some(Target::Zoom(-1)),
                48 | 96 => Some(Target::Zoom(0)),
                192 => Some(Target::Fire(Action::Command("terminal".into()))),
                _ => None,
            }
        } else if alt && !ctrl {
            match key {
                37 => Some(Target::Fire(Action::Back)),
                39 => Some(Target::Fire(Action::Forward)),
                _ => None,
            }
        } else {
            None
        };
        if let Some(action) = hit {
            self.activate(action);
            return true;
        }
        if self.edit.shown.is_none() && self.s.menu == Menu::None && self.s.data.sheet.is_none() {
            match key {
                33 | 34 => {
                    let m = self.frame.message_view.cy();
                    self.wheel(
                        (self.layout.body.cx(), m),
                        if key == 33 {
                            self.frame.message_view.h * 0.84
                        } else {
                            -self.frame.message_view.h * 0.84
                        },
                    );
                    return true;
                }
                35 => {
                    self.activate(Target::ReturnBottom);
                    return true;
                }
                36 => {
                    self.s.history.jump = Some(0);
                    self.s.history.at_end = false;
                    self.redraw();
                    return true;
                }
                13 => {
                    self.set_input(Input::Composer);
                    self.redraw();
                    return true;
                }
                _ => {}
            }
        }
        false
    }
    fn wheel(&mut self, p: Point, dy: f32) {
        let f = &self.frame;
        let s = &mut self.s;
        s.selection = None;
        let next = |a: f32, b: f32| (a - dy).clamp(0., b);
        if s.data.prompt.is_some() {
            s.modal_scroll = next(s.modal_scroll, f.modal_max)
        } else if s.menu != Menu::None {
            s.popup_scroll = next(s.popup_scroll, f.popup_max)
        } else if f.rail_view.contains(p) {
            s.rail_scroll = next(s.rail_scroll, f.rail_max);
            if s.rail_scroll + 3. >= f.rail_max && dy < 0. && s.data.can_more && !s.data.loading {
                self.fire(Action::More)
            }
        } else if s.data.sheet.is_some() {
            s.sheet_scroll = next(s.sheet_scroll, f.sheet_max)
        } else if !s.is_blank() {
            let older = s.history.at_start && dy > 0. && s.data.can_older && !s.data.loading;
            s.history.scroll(dy);
            if older {
                self.fire(Action::Older)
            }
        }
        self.redraw();
    }
    fn drag(&mut self, pos: Point, done: bool) {
        match self.s.pressed {
            Some(Target::SelectText(_)) => {
                let distance = |r: &Run| {
                    let before = r.origin.1 - pos.1;
                    let after = pos.1 - r.origin.1 - r.para.height;
                    let vert = before.max(after).max(0.);
                    let d = (pos.0 - r.origin.0 - r.para.width)
                        .max(r.origin.0 - pos.0)
                        .max(0.);
                    vert * 1000. + d
                };
                if let Some(selection) = self.s.selection.as_mut()
                    && let Some((ix, run)) = self
                        .frame
                        .runs
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
                {
                    let edge = (ix, run.hit(pos));
                    if selection.end != edge {
                        selection.end = edge;
                        self.redraw()
                    }
                }
            }
            Some(Target::Scroll(zone)) => {
                let frame = &self.frame;
                let ratio = |r: super::paint::Rect| ((pos.1 - r.y) / r.h.max(1.)).clamp(0., 1.);
                match zone {
                    ScrollArea::History => {
                        let amount = ratio(frame.timeline_track);
                        if amount >= 0.998 {
                            self.s.history.reset()
                        } else {
                            let n = self.s.data.messages.len().max(1);
                            self.s.history.at_end = false;
                            self.s.history.jump =
                                Some(((amount * n as f32).floor() as usize).min(n - 1));
                            self.s.history.jump_fraction = (amount * n as f32).fract();
                        }
                    }
                    ScrollArea::Modal => {
                        self.s.modal_scroll = ratio(frame.modal_view) * frame.modal_max
                    }
                    ScrollArea::Sheet => {
                        self.s.sheet_scroll = ratio(frame.sheet_view) * frame.sheet_max
                    }
                    ScrollArea::Sidebar => {
                        self.s.rail_scroll = ratio(frame.rail_view) * frame.rail_max
                    }
                    ScrollArea::Popup => {
                        self.s.popup_scroll = ratio(frame.popup_view) * frame.popup_max
                    }
                }
                self.redraw();
            }
            Some(Target::ResizeRail) => {
                let max = (self.layout.w - 368.).clamp(190., 420.);
                let width = pos.0.clamp(190., max);
                if done {
                    self.s.data.rail_width = width;
                    self.fire(Action::Rail {
                        folded: false,
                        width,
                    })
                } else {
                    self.s.data.rail_width = width;
                    self.redraw()
                }
            }
            Some(Target::Slider) => {
                let l = self.layout;
                let id = {
                    let choices = visible_choices(&self.s.data).collect::<Vec<_>>();
                    l.slider_index(pos.0, choices.len())
                        .and_then(|i| choices.get(i))
                        .map(|v| v.id.clone())
                };
                if let Some(v) = id {
                    if done {
                        if let Some(old) = self.slider_pending.take() {
                            self.s.data.effort = old;
                        }
                        self.fire(Action::Effort(v));
                    } else {
                        if self.slider_pending.is_none() {
                            self.slider_pending = Some(self.s.data.effort.clone())
                        }
                        self.s.data.effort = v;
                        self.redraw()
                    }
                }
            }
            _ => {}
        }
    }
    fn move_cursor(&mut self, p: Point) {
        if !self.tracking {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            self.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
        }
        let before = self.s.cursor;
        self.s.cursor = p;
        let hovered = self.frame.hit(p);
        let action = hovered.map(|h| h.action.clone());
        let help = hovered.map(|h| h.help.clone()).unwrap_or_default();
        let cursor = match &action {
            Some(Target::ResizeRail) => IDC_SIZEWE,
            Some(h) if h.is_click() => IDC_HAND,
            Some(h) if h.is_edit() => IDC_IBEAM,
            _ => IDC_ARROW,
        };
        unsafe {
            if let Ok(cur) = LoadCursorW(None, cursor) {
                SetCursor(Some(cur));
            }
        }
        if action != self.s.hover || self.s.hover_help != help {
            disarm(self.hwnd, TIP);
            self.s.hover = action;
            self.s.hover_help = help;
            self.s.tip_since = Instant::now();
            if !self.s.hover_help.is_empty() {
                clock(self.hwnd, TIP, 520)
            }
            self.redraw();
        } else if (p.0 < self.layout.rail
            && ((p.1 - before.1).abs() > 4. || before.0 >= self.layout.rail))
            || (self.s.hover == Some(Target::Plot) && (before.0 - p.0).abs() > 0.2)
        {
            self.redraw()
        }
        self.drag(p, false)
    }
    fn pointer(&mut self, msgid: u32, p: Point) {
        self.s.cursor = p;
        let hit = self.hover_window(p.0, p.1).map(|a| a.action.clone());
        if msgid == WM_LBUTTONDOWN {
            if self.s.input != Input::None && !matches!(hit, Some(Target::Text(_))) {
                self.set_input(Input::None);
                self.redraw()
            }
            if let Some(Target::SelectText(i)) = &hit
                && let Some(run) = self.frame.runs.get(*i)
            {
                let pos = (*i, run.hit(p));
                self.s.selection = Some(Selection {
                    start: pos,
                    end: pos,
                    source: run.para.source.clone(),
                });
                self.redraw();
            } else if self.s.menu == Menu::None && self.s.selection.take().is_some() {
                self.redraw()
            }
            self.s.pressed = hit;
            if self.s.pressed.is_some() {
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            self.drag(p, false);
        } else {
            self.drag(p, true);
            let pressed = self.s.pressed.take();
            unsafe {
                let _ = ReleaseCapture();
            }
            if let Some(a) = hit
                && Some(&a) == pressed.as_ref()
            {
                self.activate(a)
            }
        }
    }
    fn native_frame(&self, lp: LPARAM) -> LRESULT {
        let mut pt = POINT {
            x: (lp.0 as i16) as i32,
            y: ((lp.0 >> 16) as i16) as i32,
        };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut pt);
        }
        let k = self.layout.scale.max(0.1);
        let (x, y) = (pt.x as f32 / k, pt.y as f32 / k);
        let l = self.layout;
        if !self.s.maximized {
            let hit = match (x < 4., x > l.w - 4., y < 4., y > l.h - 4.) {
                (true, _, true, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, true, _, true) => HTBOTTOMRIGHT,
                (true, _, _, _) => HTLEFT,
                (_, true, _, _) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                (_, _, _, true) => HTBOTTOM,
                _ => 0,
            };
            if hit != 0 {
                return LRESULT(hit as isize);
            }
        }
        if y < 36. && self.frame.hit((x, y)).is_none() {
            LRESULT(HTCAPTION as isize)
        } else {
            LRESULT(HTCLIENT as isize)
        }
    }
    fn timer(&mut self, id: usize) {
        if id != TICK {
            disarm(self.hwnd, id)
        }
        match id {
            TICK => {
                self.visible();
                self.refresh(false)
            }
            TIP => {
                if !self.s.hover_help.is_empty() {
                    self.redraw()
                }
            }
            ALERT => {
                if self
                    .s
                    .toast
                    .as_ref()
                    .is_some_and(|(_, t)| *t < Instant::now())
                {
                    self.s.toast = None;
                    self.redraw()
                }
            }
            QUERY => {
                if self.s.menu == Menu::Search {
                    self.fire(Action::Search(self.s.filter.clone()))
                }
            }
            REFRESH | FOLLOW => {
                self.wake.1.store(false, Ordering::Release);
                self.refresh(false);
            }
            _ => {}
        }
    }
    fn visible(&mut self) {
        let active =
            unsafe { !IsIconic(self.hwnd).as_bool() && IsWindowVisible(self.hwnd).as_bool() };
        if active != self.last_visible {
            self.last_visible = active;
            clock(self.hwnd, TICK, if active { 1200 } else { 6000 });
            if active {
                self.redraw()
            } else {
                // 命中表也引用可见文字布局；一并丢弃，避免保留上个目标的画刷。
                self.frame = Frame::default();
                self.canvas = None;
                self.history.reset();
                self.s.clear_hover();
                disarm(self.hwnd, TIP);
                if self.s.data.listening {
                    self.fire(Action::CancelVoice)
                }
            }
        }
    }
    fn handle(&mut self, id: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match id {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = unsafe { BeginPaint(self.hwnd, &mut ps) };
                if !hdc.is_invalid() && unsafe { !IsIconic(self.hwnd).as_bool() } {
                    self.paint(hdc, false)
                }
                unsafe {
                    let _ = EndPaint(self.hwnd, &ps);
                }
            }
            WM_PRINTCLIENT | WM_PRINT => {
                if wp.0 != 0 {
                    self.paint(HDC(wp.0 as _), true)
                }
            }
            FIRST_RENDER => {
                self.backend.action(Action::FirstPaint, &mut self.s.data);
            }
            DRAW_FAIL => {
                if self.retry {
                    self.canvas = None;
                    self.history.reset();
                    let answer = unsafe {
                        MessageBoxW(
                            Some(self.hwnd),
                            w!("无法重建绘图组件。选择“重试”重新绘制，或选择“取消”请求关闭窗口。"),
                            w!("Codex Studio"),
                            MB_RETRYCANCEL | MB_ICONERROR,
                        )
                    };
                    if answer == IDRETRY {
                        self.retry = false;
                        self.redraw()
                    } else {
                        self.fire(Action::Close)
                    }
                } else {
                    self.retry = true;
                    self.canvas = None;
                    self.history.reset();
                    self.redraw()
                }
            }
            WM_NCHITTEST => return Some(self.native_frame(lp)),
            SIZE_CHANGED => {
                self.visible();
                if self.last_visible {
                    self.redraw()
                }
            }
            WM_DPICHANGED => {
                if lp.0 != 0 {
                    let r = unsafe { *(lp.0 as *const RECT) };
                    unsafe {
                        let _ = SetWindowPos(
                            self.hwnd,
                            None,
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            SWP_NOACTIVATE | SWP_NOZORDER,
                        );
                    }
                    self.history.reset();
                    self.redraw();
                }
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                self.s.os_dark = current_dark();
                self.redraw();
            }
            WM_ACTIVATEAPP if wp.0 == 0 => {
                if self.s.data.listening {
                    self.fire(Action::CancelVoice)
                }
                if self.s.data.prompt.is_none() {
                    self.clear_menu()
                }
                self.s.clear_hover();
                self.redraw();
                return None;
            }
            WM_COMMAND if ((wp.0 >> 16) & 65535) as u32 == EN_CHANGE => {
                if self.edit.shown.is_some_and(|h| h.0 as isize == lp.0) {
                    self.edit_changed()
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                let pos = self.mouse_point(lp);
                if id == WM_LBUTTONDBLCLK
                    && let Some(Hot {
                        action: Target::SelectText(i),
                        ..
                    }) = self.frame.hit(pos)
                    && let Some(run) = self.frame.runs.get(*i)
                {
                    self.s.selection = Some(Selection {
                        start: (*i, 0),
                        end: (*i, run.para.source.encode_utf16().count() as u32),
                        source: run.para.source.clone(),
                    });
                    self.redraw()
                } else {
                    self.pointer(
                        if id == WM_LBUTTONDBLCLK {
                            WM_LBUTTONDOWN
                        } else {
                            id
                        },
                        pos,
                    )
                }
            }
            WM_RBUTTONUP => {
                if self.s.data.prompt.is_none() && self.s.data.sheet.is_none() {
                    let p = self.mouse_point(lp);
                    self.s.cursor = p;
                    if let Some(Hot {
                        action: Target::SelectText(i),
                        ..
                    }) = self.frame.hit(p)
                        && let Some(run) = self.frame.runs.get(*i)
                    {
                        let pos = (*i, run.hit(p));
                        if self.s.selection.as_ref().is_none_or(|s| {
                            s.range(*i, run.para.source.encode_utf16().count() as u32)
                                .is_none()
                        }) {
                            self.s.selection = Some(Selection {
                                start: pos,
                                end: pos,
                                source: run.para.source.clone(),
                            })
                        }
                        self.s.menu_origin = p;
                        self.activate(Target::Popup(Menu::Selection));
                    } else if let Some(Hot {
                        action: Target::Fire(Action::Select(id)),
                        ..
                    }) = self.frame.hit(p)
                    {
                        self.activate(Target::ThreadMenu(id.clone()));
                    } else if self.frame.message_view.contains(p)
                        && !self.s.data.active_id.is_empty()
                    {
                        self.activate(Target::ThreadMenu(self.s.data.active_id.clone()));
                    } else if self.layout.editor.contains(p) {
                        self.activate(Target::Text(Input::Composer))
                    }
                }
            }
            WM_CAPTURECHANGED => {
                self.s.pressed = None;
                if let Some(old) = self.slider_pending.take() {
                    self.s.data.effort = old;
                    self.redraw()
                }
            }
            WM_MOUSEMOVE => self.move_cursor(self.mouse_point(lp)),
            WM_MOUSELEAVE => {
                self.tracking = false;
                self.s.cursor = (-1., -1.);
                self.s.clear_hover();
                self.redraw()
            }
            WM_SETCURSOR if (lp.0 & 65535) as u32 == HTCLIENT => {
                let cursor = match self.s.hover.as_ref() {
                    Some(Target::ResizeRail) => IDC_SIZEWE,
                    Some(h) if h.is_click() => IDC_HAND,
                    Some(h) if h.is_edit() => IDC_IBEAM,
                    _ => IDC_ARROW,
                };
                unsafe {
                    if let Ok(cur) = LoadCursorW(None, cursor) {
                        SetCursor(Some(cur));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_MOUSEWHEEL => {
                let mut p = POINT {
                    x: (lp.0 as i16) as i32,
                    y: ((lp.0 >> 16) as i16) as i32,
                };
                unsafe {
                    let _ = ScreenToClient(self.hwnd, &mut p);
                }
                let z = self.layout.scale.max(0.1);
                let delta = ((wp.0 >> 16) as i16) as f32 / 120.;
                if vkey(VK_CONTROL) && self.s.data.prompt.is_none() {
                    self.activate(Target::Zoom(if delta > 0. { 1 } else { -1 }))
                } else {
                    self.wheel((p.x as f32 / z, p.y as f32 / z), delta * 78.)
                }
            }
            WM_DROPFILES => {
                let h = HDROP(wp.0 as _);
                if self.s.data.prompt.is_none() && self.s.data.sheet.is_none() {
                    let files = paths(h);
                    if !files.is_empty() {
                        self.fire(Action::DropFiles(files))
                    }
                }
                unsafe { DragFinish(h) }
            }
            WM_CHAR
                if wp.0 >= 32
                    && self.s.data.prompt.is_none()
                    && self.s.data.sheet.is_none()
                    && self.s.menu == Menu::None =>
            {
                self.set_input(Input::Composer);
                self.redraw();
                later(self.hwnd, CHAR_TO_EDIT, WM_CHAR as usize, wp.0 as isize)
            }
            CHAR_TO_EDIT => {
                if self.s.input == Input::None {
                    return Some(LRESULT(0));
                }
                let mut ps = RECT::default();
                if unsafe { GetClientRect(self.hwnd, &mut ps) }.is_ok() {
                    let dc = unsafe { GetDC(Some(self.hwnd)) };
                    if !dc.is_invalid() {
                        self.paint(dc, false);
                        unsafe {
                            ReleaseDC(Some(self.hwnd), dc);
                        }
                    }
                }
                if let Some(h) = self.edit.shown {
                    match wp.0 as u32 {
                        WM_CHAR => later(h, WM_CHAR, lp.0 as usize, 0),
                        WM_PASTE => later(h, WM_PASTE, 0, 0),
                        EM_SETSEL => later(h, EM_SETSEL, 0, -1),
                        _ => (),
                    }
                }
            }
            WM_CLOSE => {
                if self.s.data.prompt.is_none() {
                    self.fire(Action::Close)
                } else {
                    self.notice("请先处理当前确认请求。")
                }
            }
            WM_TIMER => self.timer(wp.0),
            MSG_WAKE => {
                let delay = if self.last_visible { 16 } else { 450 };
                let passed = self.last_poll.elapsed().as_millis();
                if passed >= delay {
                    self.wake.1.store(false, Ordering::Release);
                    self.refresh(false)
                } else {
                    clock(self.hwnd, REFRESH, ((delay - passed) as u32).max(10))
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

unsafe extern "system" fn wndproc(h: HWND, id: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match id {
        WM_NCCALCSIZE => return LRESULT(0),
        WM_ERASEBKGND => return LRESULT(1),
        WM_GETMINMAXINFO if l.0 != 0 => {
            unsafe {
                let record = &mut *(l.0 as *mut MINMAXINFO);
                let scale = GetDpiForWindow(h).max(96) as f32 / 96.;
                record.ptMinTrackSize = POINT {
                    x: (470. * scale) as i32,
                    y: (380. * scale) as i32,
                };
                let display = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(display, &mut mi).as_bool() {
                    let r = mi.rcWork;
                    let screen = mi.rcMonitor;
                    record.ptMaxPosition = POINT {
                        x: r.left - screen.left,
                        y: r.top - screen.top,
                    };
                    record.ptMaxSize = POINT {
                        x: r.right - r.left,
                        y: r.bottom - r.top,
                    };
                }
            }
            return LRESULT(0);
        }
        WM_SIZE => {
            later(h, SIZE_CHANGED, 0, 0);
            return LRESULT(0);
        }
        WM_DESTROY => {
            WINDOW.with(|q| {
                if let Ok(slot) = q.try_borrow()
                    && let Some(a) = slot.as_ref()
                {
                    a.wake.0.store(0, Ordering::Release);
                }
            });
            unsafe {
                PostQuitMessage(0);
            }
            return LRESULT(0);
        }
        FIRE_CLOSE => {
            unsafe {
                let _ = DestroyWindow(h);
            }
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let (br, bg, fg) = EDIT_BRUSH.get();
            if br != 0 {
                unsafe {
                    let dc = HDC(w.0 as _);
                    SetTextColor(dc, rgb(fg));
                    SetBkColor(dc, rgb(bg));
                }
                return LRESULT(br);
            }
        }
        _ => {}
    }
    let result = WINDOW.with(|q| {
        let Ok(mut slot) = q.try_borrow_mut() else {
            if id == MSG_WAKE {
                clock(h, FOLLOW, 35);
                return Some(LRESULT(0));
            }
            if id == WM_CLOSE {
                return Some(LRESULT(0));
            }
            return None;
        };
        slot.as_mut().and_then(|a| a.handle(id, w, l))
    });
    result.unwrap_or_else(|| unsafe { DefWindowProcW(h, id, w, l) })
}

fn inner(backend: Box<dyn Backend>, english: bool) -> Result<(), String> {
    let canvas = Canvas::new().map_err(|_| "无法创建 Windows 原生绘图设备。")?;
    unsafe {
        let instance = HINSTANCE(
            GetModuleHandleW(None)
                .map_err(|_| "无法获取当前程序句柄。")?
                .0,
        );
        let class = w!("CodexStudio.Native.Window");
        let wc = WNDCLASSW {
            style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), PCWSTR(1_usize as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err("无法注册原生窗口。".into());
        }
        let k = GetDpiForSystem().max(96) as f32 / 96.;
        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let wide = ((1280. * k) as i32).min(screen_w * 94 / 100).max(470);
        let high = ((815. * k) as i32).min(screen_h * 90 / 100).max(380);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Codex Studio"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (screen_w - wide) / 2,
            (screen_h - high) / 2,
            wide,
            high,
            None,
            None,
            Some(instance),
            None,
        )
        .map_err(|_| "无法创建 Codex Studio 窗口。")?;
        let edit = Edit::make(window, instance)?;
        DragAcceptFiles(window, true);
        let wake = Wake(
            Arc::new(std::sync::atomic::AtomicIsize::new(window.0 as isize)),
            Arc::default(),
        );
        let mut app = App {
            hwnd: window,
            backend,
            s: State::new(current_dark(), english),
            frame: Frame::default(),
            layout: Layout::default(),
            history: History::default(),
            canvas: Some(canvas),
            edit,
            wake: wake.clone(),
            last_poll: Instant::now(),
            last_visible: true,
            tracking: false,
            retry: false,
            slider_pending: None,
        };
        app.history.bind(wake.clone());
        app.backend.bind(wake);
        app.refresh(false);
        WINDOW.with(|v| *v.borrow_mut() = Some(app));
        clock(window, TICK, 1200);
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let _ = UpdateWindow(window);
        let result = loop {
            let mut m = MSG::default();
            let value = GetMessageW(&mut m, None, 0, 0).0;
            if value < 0 {
                break Err("窗口消息循环意外停止。".into());
            }
            if value == 0 {
                break Ok(());
            }
            if m.message == WM_MOUSEWHEEL && m.hwnd != window {
                let forward = WINDOW.with(|q| {
                    q.try_borrow().ok().is_some_and(|v| {
                        v.as_ref().is_some_and(|app| {
                            if app.edit.shown != Some(m.hwnd) {
                                return false;
                            }
                            let mut pt = POINT {
                                x: (m.lParam.0 as i16) as i32,
                                y: ((m.lParam.0 >> 16) as i16) as i32,
                            };
                            let _ = ScreenToClient(window, &mut pt);
                            let z = app.layout.scale.max(0.1);
                            app.s.input != Input::Composer
                                || !app
                                    .layout
                                    .editor
                                    .contains((pt.x as f32 / z, pt.y as f32 / z))
                        })
                    })
                });
                if forward {
                    m.hwnd = window
                }
            }
            if matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
                // 初次直接打字也要把原始按键交给 EDIT，方便中文输入法定位候选窗。
                let key = m.wParam.0 as u32;
                if m.hwnd == window
                    && m.message == WM_KEYDOWN
                    && matches!(key,32|48..=90|96..=111|186..=192|219..=222|229|231)
                    && !vkey(VK_CONTROL)
                    && !vkey(VK_MENU)
                {
                    WINDOW.with(|q| {
                        if let Ok(mut v) = q.try_borrow_mut()
                            && let Some(app) = v.as_mut()
                            && app.s.data.prompt.is_none()
                            && app.s.data.sheet.is_none()
                            && app.s.menu == Menu::None
                        {
                            app.set_input(Input::Composer);
                            let dc = GetDC(Some(window));
                            if !dc.is_invalid() {
                                app.paint(dc, false);
                                ReleaseDC(Some(window), dc);
                            }
                            if let Some(edit) = app.edit.shown {
                                m.hwnd = edit;
                            }
                        }
                    })
                }
                let eaten = WINDOW.with(|v| {
                    v.try_borrow_mut().ok().is_some_and(|mut st| {
                        st.as_mut().is_some_and(|a| {
                            if m.hwnd != a.hwnd && Some(m.hwnd) != a.edit.shown {
                                return false;
                            }
                            // 按住回车不重复提交。同一轮回执未返回前，继续保留编辑内容。
                            if key == 13
                                && (m.lParam.0 & (1 << 30)) != 0
                                && a.s.input == Input::Composer
                                && !vkey(VK_SHIFT)
                                && !IME_BUSY.get()
                            {
                                return true;
                            }
                            a.key(key)
                        })
                    })
                });
                if eaten {
                    continue;
                }
            }
            // 只翻译按下消息，避免把缺少硬件扫描码的辅助键释放消息再翻译成字符。
            if matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
                let _ = TranslateMessage(&m);
            }
            DispatchMessageW(&m);
        };
        let state = WINDOW.with(|v| v.borrow_mut().take());
        drop(state);
        let _ = UnregisterClassW(class, Some(instance));
        result
    }
}
pub fn run(backend: Box<dyn Backend>) -> Result<(), String> {
    run_locale(backend, false)
}
pub fn run_locale(backend: Box<dyn Backend>, english: bool) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let out = inner(backend, english);
        if initialized {
            CoUninitialize()
        }
        out
    }
}
