//! 纯界面状态和布局。所有模型、权限、历史和可用功能来自真实后端快照。
use super::{
    api::{Action, Choice, Data},
    paint::{Point, Rect, rect},
};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Menu {
    #[default]
    None,
    Top(u8),
    Product,
    More,
    Profile,
    Selection,
    Effort,
    Model,
    Speed,
    Access,
    Add,
    Attachments,
    Machine,
    Project,
    Search,
    Thread,
    Right,
    Theme,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Input {
    #[default]
    None,
    Composer,
    Search,
    Answer(usize),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Quiet,
    Dismiss,
    Minimize,
    Maximize,
    Rail,
    ResizeRail,
    Popup(Menu),
    ToggleRecents,
    ToggleProjects,
    Fire(Action),
    Text(Input),
    Slider,
    Tool(String),
    Expand(String),
    TextLimit(String, usize),
    Copy(usize, usize, usize),
    CopyBlock(std::rc::Rc<str>),
    Web(String),
    Answer(String, String),
    Respond(String, bool),
    Jump(usize),
    ReturnBottom,
    SelectAll,
    Paste,
    Zoom(i8),
    Image(usize, usize),
    CloseSheet,
    SheetButton(String),
    ThreadMenu(String),
    Plot,
    Scroll(ScrollArea),
    SelectText(usize),
    CopySelected,
}
impl Target {
    pub fn is_edit(&self) -> bool {
        matches!(self, Self::Text(_) | Self::SelectText(_))
    }
    pub fn is_click(&self) -> bool {
        !matches!(
            self,
            Self::Quiet
                | Self::Dismiss
                | Self::Plot
                | Self::ResizeRail
                | Self::Text(_)
                | Self::SelectText(_)
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollArea {
    History,
    Sheet,
    Popup,
    Modal,
    Sidebar,
}
pub struct Run {
    pub para: super::paint::Paragraph,
    pub origin: Point,
    pub message: usize,
}
impl Run {
    pub fn hit(&self, p: Point) -> u32 {
        self.para.at(p.0 - self.origin.0, p.1 - self.origin.1)
    }
}
#[derive(Clone, Debug)]
pub struct Selection {
    pub start: (usize, u32),
    pub end: (usize, u32),
    pub source: std::rc::Rc<str>,
}
impl Selection {
    pub fn range(&self, index: usize, count: u32) -> Option<(u32, u32)> {
        let (a, b) = if self.start < self.end {
            (self.start, self.end)
        } else {
            (self.end, self.start)
        };
        if index < a.0 || index > b.0 {
            return None;
        }
        let low = if a.0 == index { a.1.min(count) } else { 0 };
        let high = if b.0 == index { b.1.min(count) } else { count };
        (low < high).then_some((low, high.saturating_sub(low)))
    }
    pub fn plain(&self, runs: &[Run]) -> String {
        if !runs
            .get(self.start.0)
            .is_some_and(|r| r.para.source == self.source)
        {
            return String::new();
        }
        let mut output = String::new();
        for (i, r) in runs.iter().enumerate() {
            let src = &r.para.source;
            if let Some((index, length)) = self.range(i, src.encode_utf16().count() as u32) {
                if !output.is_empty() {
                    output.push('\n')
                }
                let chars = src
                    .encode_utf16()
                    .skip(index as usize)
                    .take(length as usize)
                    .collect::<Vec<_>>();
                output.push_str(&String::from_utf16_lossy(&chars));
            }
        }
        output
    }
}
pub struct Hot {
    pub r: Rect,
    pub action: Target,
    pub help: String,
}
#[derive(Default)]
pub struct Frame {
    pub nodes: Vec<Hot>,
    pub edit: Option<Rect>,
    pub editor_fill: Option<u32>,
    pub secret: bool,
    pub sheet_max: f32,
    pub modal_max: f32,
    pub rail_max: f32,
    pub popup_max: f32,
    pub message_view: Rect,
    pub sheet_view: Rect,
    pub popup_view: Rect,
    pub modal_view: Rect,
    pub rail_view: Rect,
    pub hint: bool,
    pub answers: Vec<Rect>,
    pub timeline_track: Rect,
    pub runs: Vec<Run>,
}
impl Frame {
    pub fn hit(&self, p: Point) -> Option<&Hot> {
        self.nodes.iter().rev().find(|hot| hot.r.contains(p))
    }
    pub fn add(&mut self, r: Rect, action: Target, help: &str) {
        if r.w > 0. && r.h > 0. {
            self.nodes.push(Hot {
                r,
                action,
                help: help.to_string(),
            })
        }
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Layout {
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub rail: f32,
    pub body: Rect,
    pub input: Rect,
    pub editor: Rect,
    pub tools_y: f32,
    pub send: Rect,
    pub model: Rect,
    pub mic: Rect,
    pub permission: Rect,
    pub tray: Rect,
    pub effort: Rect,
    pub slider: Rect,
    pub railrows: f32,
    pub narrow: bool,
    pub overlay: bool,
}
impl Layout {
    pub fn make(w: f32, h: f32, scale: f32, state: &State) -> Self {
        let d = &state.data;
        let narrow = w < 728.;
        let visible = !d.folded && (!narrow || state.show_narrow);
        let base = if d.rail_width.is_finite() && d.rail_width >= 185. {
            d.rail_width.clamp(190., 420.)
        } else {
            260.
        };
        let rail = if visible {
            base.min((w - 68.).max(0.))
        } else {
            0.
        };
        let overlay = visible && narrow;
        let left = if overlay { 0. } else { rail };
        let body = rect(left, 36., (w - left).max(1.), h - 36.);
        let width = (body.w - if body.w <= 540. { 24. } else { 52. }).clamp(100., 736.);
        let lines = d.draft.lines().count() + usize::from(d.draft.ends_with('\n'));
        let extra = ((lines.saturating_sub(1).min(4) * 20) as f32
            + if d.files.is_empty() { 0. } else { 30. })
        .min((h - 270.).max(30.));
        let input = rect(
            body.cx() + 0.5 / scale - width / 2.,
            h - 113.333 - extra,
            width,
            98. + extra,
        );
        let tray = rect(input.x + 13., input.y - 40., input.w - 26., 56.);
        let tools_y = input.bottom() - 22.;
        let send = rect(input.right() - 36., tools_y - 14., 28., 28.);
        let mic = if d.cloud || d.listening {
            rect(send.x - 36., tools_y - 14., 28., 28.)
        } else {
            Rect::default()
        };
        let model_end = if mic.w > 0. { mic.x - 6. } else { send.x - 8. };
        let model_w: f32 = if width < 395. {
            92.
        } else if state.en && !d.cloud {
            match state.effort_name().to_ascii_lowercase().as_str() {
                "light" => 100.,
                "medium" => 119.,
                "extra high" => 133.,
                "persistent" => 141.,
                _ => 106.,
            }
        } else if state.forever() {
            163.
        } else {
            139.
        };
        let model_w = model_w.min((model_end - input.x - 44.).max(45.));
        let model = rect(model_end - model_w, tools_y - 14., model_w, 28.);
        let perm_x = input.x + 38.;
        let permission = rect(
            perm_x,
            tools_y - 14.,
            (model.x - perm_x - 5.).clamp(0., 170.),
            28.,
        );
        let effort_w = 253.5_f32.min((w - 18.).max(160.));
        let effort = rect(
            (model.right() - effort_w - 0.5).clamp(6., (w - 6. - effort_w).max(6.)),
            (model.y - 103.).max(43.),
            effort_w,
            95.,
        );
        let slider = rect(effort.x + 12., effort.y + 59.5, effort.w - 60., 24.);
        let railrows = if d.cloud { 244. } else { 213. };
        let shift = if d.files.is_empty() { 0. } else { 30. };
        let editor = rect(
            input.x + 12.,
            input.y + 13. + shift,
            input.w - 24.,
            40. + extra - shift,
        );
        Self {
            w,
            h,
            scale,
            rail,
            body,
            input,
            editor,
            tools_y,
            send,
            model,
            mic,
            permission,
            tray,
            effort,
            slider,
            railrows,
            narrow,
            overlay,
        }
    }
    pub fn fit_model(&mut self, c: &super::paint::Canvas, state: &State) {
        if self.model.w < 100. {
            return;
        }
        let extra = if matches!(state.data.speed.as_str(), "priority" | "fast" | "ultrafast") {
            14.
        } else {
            0.
        };
        let needed = c.measure(&state.model_name(), 13.1, 400)
            + c.measure(state.effort_name(), 13.333, 400)
            + 20.
            + extra;
        let right = self.model.right();
        let limit = (right - self.input.x - 102.).clamp(104., 250.);
        let width = needed.clamp(self.model.w.min(limit), limit);
        if width > self.model.w + 2. {
            self.model.x = right - width;
            self.model.w = width;
            self.permission.w = self
                .permission
                .w
                .min((self.model.x - self.permission.x - 5.).max(0.));
        }
    }
    pub fn px(self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }
    pub fn slider_x(self, index: usize, count: usize) -> f32 {
        let s = self.slider;
        s.x + 13.
            + (s.w - 26.).max(1.)
                * (index as f32 / count.saturating_sub(1).max(1) as f32).clamp(0., 1.)
    }
    pub fn slider_index(self, x: f32, count: usize) -> Option<usize> {
        let high = count.checked_sub(1)?;
        Some(
            (((x - self.slider.x - 13.) / (self.slider.w - 26.).max(1.)).clamp(0., 1.)
                * high as f32)
                .round() as usize,
        )
    }
}

pub fn selected<'a>(items: &'a [Choice], id: &'a str) -> &'a str {
    items
        .iter()
        .find(|c| c.id == id && !c.label.is_empty())
        .map_or(id, |c| c.label.as_str())
}
pub fn is_persistent(v: &str) -> bool {
    matches!(
        v.to_ascii_lowercase().as_str(),
        "persistent" | "infinite" | "infinity"
    )
}
pub fn is_full(v: &str) -> bool {
    matches!(v, "danger-full-access" | "full" | "full-access")
}
pub fn visible_choices(data: &Data) -> impl Iterator<Item = &Choice> {
    data.efforts.iter().filter(|m| !is_persistent(&m.id))
}
#[derive(Default)]
pub struct Viewport {
    pub offset: f32,
    pub at_start: bool,
    pub at_end: bool,
    pub anchor: Option<(String, f32)>,
    pub jump: Option<usize>,
    pub jump_fraction: f32,
    pub delta: f32,
    pub leading: usize,
    pub trailing: usize,
}
impl Viewport {
    pub fn reset(&mut self) {
        *self = Self {
            at_end: true,
            ..Default::default()
        }
    }
    pub fn scroll(&mut self, dy: f32) {
        self.delta += dy;
        if dy > 0. {
            self.at_end = false;
        }
    }
}
pub struct State {
    pub data: Data,
    pub en: bool,
    pub os_dark: bool,
    pub show_narrow: bool,
    pub menu: Menu,
    pub cursor: Point,
    pub hover: Option<Target>,
    pub pressed: Option<Target>,
    pub tip_since: Instant,
    pub hover_help: String,
    pub toast: Option<(String, Instant)>,
    pub input: Input,
    pub filter: String,
    pub answers: HashMap<String, String>,
    pub prompt_id: String,
    pub selected_thread: String,
    pub menu_origin: Point,
    pub projects: bool,
    pub recents: bool,
    pub sheet_scroll: f32,
    pub rail_scroll: f32,
    pub modal_scroll: f32,
    pub popup_scroll: f32,
    pub history: Viewport,
    pub expanded: HashSet<String>,
    pub unfolded: HashMap<String, usize>,
    pub zoom: f32,
    pub maximized: bool,
    pub selection: Option<Selection>,
    pub current: String,
    pub sheet_title: String,
    pub first_paint: bool,
    pub latest_toast: String,
}
impl State {
    pub fn new(os_dark: bool, en: bool) -> Self {
        let mut history = Viewport::default();
        history.reset();
        Self {
            data: Data::default(),
            en,
            os_dark,
            show_narrow: false,
            menu: Menu::None,
            cursor: (-1., -1.),
            hover: None,
            pressed: None,
            tip_since: Instant::now(),
            hover_help: String::new(),
            toast: None,
            input: Input::None,
            filter: String::new(),
            answers: HashMap::new(),
            prompt_id: String::new(),
            selected_thread: String::new(),
            menu_origin: (25., 120.),
            projects: true,
            recents: true,
            sheet_scroll: 0.,
            rail_scroll: 0.,
            modal_scroll: 0.,
            popup_scroll: 0.,
            history,
            expanded: HashSet::new(),
            unfolded: HashMap::new(),
            zoom: 1.,
            maximized: false,
            selection: None,
            current: String::new(),
            sheet_title: String::new(),
            first_paint: false,
            latest_toast: String::new(),
        }
    }
    pub fn dark(&self) -> bool {
        match self.data.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => self.os_dark,
        }
    }
    pub fn tr<'a>(&self, zh: &'a str, en: &'a str) -> &'a str {
        if self.en { en } else { zh }
    }
    pub fn is_blank(&self) -> bool {
        self.data.active_id.is_empty() && self.data.messages.is_empty()
    }
    pub fn model_name(&self) -> String {
        let s = selected(&self.data.models, &self.data.model);
        if s.is_empty() {
            return self.tr("模型", "Model").into();
        }
        let label = if !self.data.cloud {
            s.strip_prefix("GPT-").unwrap_or(s)
        } else {
            s
        };
        if let Some((base, tier)) = label.rsplit_once('-')
            && matches!(tier, "Astra" | "Sol" | "Terra")
        {
            return format!("{base} {tier}");
        }
        label.to_owned()
    }
    pub fn effort_name(&self) -> &str {
        selected(&self.data.efforts, &self.data.effort)
    }
    pub fn forever(&self) -> bool {
        is_persistent(&self.data.effort)
    }
    pub fn full(&self) -> bool {
        is_full(&self.data.access)
            || (self.data.access.is_empty() && self.access_label().contains("完全访问"))
    }
    pub fn access_label(&self) -> &str {
        let v = selected(&self.data.permissions, &self.data.access);
        if v.is_empty() {
            self.tr("权限", "Permissions")
        } else {
            v
        }
    }
    pub fn project_name(&self) -> &str {
        if self.data.project.is_empty() {
            self.tr("选择项目", "Choose project")
        } else {
            selected(&self.data.projects, &self.data.project)
        }
    }
    pub fn account(&self) -> &str {
        if self.data.profile.is_empty() {
            "Codex"
        } else {
            &self.data.profile
        }
    }
    pub fn message(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now() + Duration::from_millis(3200)))
    }
    pub fn clear_hover(&mut self) {
        self.hover = None;
        self.hover_help.clear();
        self.tip_since = Instant::now()
    }
    pub fn open(&mut self, m: Menu) {
        self.menu = if self.menu == m { Menu::None } else { m };
        self.popup_scroll = 0.;
        self.clear_hover();
    }
    pub fn sync(&mut self) -> bool {
        let mut changed = false;
        if self.current != self.data.active_id {
            self.current.clone_from(&self.data.active_id);
            self.selection = None;
            self.history.reset();
            self.unfolded.clear();
            self.expanded.clear();
            self.show_narrow = false;
            self.menu = Menu::None;
            changed = true;
        }
        if self.data.scroll_end {
            self.history.reset();
            self.data.scroll_end = false;
            changed = true;
        }
        let sheet = self.data.sheet.as_ref().map_or("", |p| p.title.as_str());
        if sheet != self.sheet_title {
            self.sheet_title = sheet.to_owned();
            self.sheet_scroll = 0.;
            self.show_narrow = false;
            self.menu = Menu::None;
            self.clear_hover();
            changed = true;
        }
        let key = self.data.prompt.as_ref().map_or("", |p| p.id.as_str());
        if key != self.prompt_id {
            self.prompt_id = key.to_owned();
            self.answers.clear();
            self.menu = Menu::None;
            self.modal_scroll = 0.;
            self.clear_hover();
            changed = true;
        }
        if self.latest_toast != self.data.toast {
            self.latest_toast.clone_from(&self.data.toast);
            if !self.data.toast.is_empty() {
                self.message(self.data.toast.clone());
                changed = true
            }
        }
        changed
    }
    pub fn complete(&self) -> bool {
        self.data.prompt.as_ref().is_some_and(|p| {
            p.questions.iter().all(|q| {
                q.optional
                    || self
                        .answers
                        .get(&q.id)
                        .is_some_and(|a| !a.trim().is_empty())
            })
        })
    }
    pub fn input_value(&self) -> &str {
        match self.input {
            Input::None => "",
            Input::Composer => &self.data.draft,
            Input::Search => &self.filter,
            Input::Answer(i) => self
                .data
                .prompt
                .as_ref()
                .and_then(|p| p.questions.get(i))
                .and_then(|q| self.answers.get(&q.id))
                .map_or("", |s| s.as_str()),
        }
    }
}
