//! 原生壳与业务层的接口。窗口仅渲染快照，不持有认证、网络或服务端对象。
//! 后端自行保留原始消息与身份。只有用户实际触发操作时才发送 Action。
use std::path::PathBuf;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub(crate) const MSG_WAKE: u32 = WM_APP + 33;

/// 可传给后台线程；合并高频通知由窗口实现，调用方不需要轮询窗口句柄。
#[derive(Clone)]
pub struct Wake(
    pub(crate) std::sync::Arc<std::sync::atomic::AtomicIsize>,
    pub(crate) std::sync::Arc<std::sync::atomic::AtomicBool>,
);
impl Wake {
    pub fn notify(&self) {
        use std::sync::atomic::Ordering;
        let hwnd = self.0.load(Ordering::Acquire);
        if hwnd != 0 && !self.1.swap(true, Ordering::AcqRel) {
            let ok = unsafe { PostMessageW(Some(HWND(hwnd as _)), MSG_WAKE, WPARAM(0), LPARAM(0)) };
            if ok.is_err() {
                self.1.store(false, Ordering::Release)
            }
        }
    }
}
pub trait Backend {
    /// 绑定时调用一次。已有 egui::Context 可用 request_repaint 回调调用 wake.notify()。
    fn bind(&mut self, _wake: Wake) {}
    /// 初始、唤醒、低频计时和操作后调用。只更新变动字段，尤其避免复制全部历史。
    fn poll(&mut self, data: &mut Data) -> bool;
    /// 由窗口线程调用。后台操作请异步入队，不要阻塞当前消息循环。
    fn action(&mut self, event: Action, data: &mut Data);
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
}
impl Choice {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
        }
    }
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Thread {
    pub id: String,
    pub title: String,
    pub project: String,
    pub pinned: bool,
    pub busy: bool,
    pub unread: bool,
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Message {
    pub id: String,
    /// 与 app::Message.kind 一致，例如 userMessage、agentMessage、commandExecution。
    pub kind: String,
    pub title: String,
    pub text: String,
    pub pending: bool,
    /// 真值表示可点击请求完整正文，调用 Action::Expand(id)；载入后置回 false。
    pub expandable: bool,
    /// 只传受信任的本地图片附件；不要传入消息正文中解析出的路径。
    pub images: Vec<PathBuf>,
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Button {
    pub label: String,
    pub command: String,
    pub selected: bool,
    pub disabled: bool,
}
impl Button {
    pub fn new(label: impl Into<String>, command: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            command: command.into(),
            ..Default::default()
        }
    }
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Row {
    pub title: String,
    pub detail: String,
    /// 空值表示该行本身不可点击；按钮各自使用独立的命令。
    pub command: String,
    pub selected: bool,
    pub buttons: Vec<Button>,
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Sheet {
    pub title: String,
    pub subtitle: String,
    pub rows: Vec<Row>,
    /// 缺样位置使用 NaN；空序列不显示图。
    pub points: Vec<f32>,
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Question {
    pub id: String,
    pub text: String,
    pub secret: bool,
    /// 为真表示允许显式留空，未指定时要求填写或选择。
    pub optional: bool,
    pub options: Vec<Choice>,
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Prompt {
    /// 每个待答请求标识唯一。响应时必须核对当前请求仍然匹配此标识。
    pub id: String,
    pub title: String,
    pub detail: String,
    pub questions: Vec<Question>,
    pub accept: String,
    pub decline: String,
}
#[derive(Default, Debug)]
pub struct Data {
    pub online: bool,
    /// 轻量档缩小可重建的排版缓存，图片仅在用户显式展开时读取。
    pub light: bool,
    pub busy: bool,
    pub loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub can_older: bool,
    pub can_more: bool,
    pub listening: bool,
    pub cloud: bool,
    pub profile: String,
    pub plan: String,
    /// 剩余额度百分比 0..=100，未知时 None。
    pub quota: Option<f32>,
    pub project: String,
    pub cwd: String,
    pub branch: String,
    /// 当前会话。空 id 且 messages 为空表示新对话。
    pub active_id: String,
    pub title: String,
    pub threads: Vec<Thread>,
    pub messages: Vec<Message>,
    pub projects: Vec<Choice>,
    /// 当前输入框；编辑时由壳更新并发送 Edited，后端仅在换会话、听写或清空时回写。
    pub draft: String,
    pub files: Vec<String>,
    pub models: Vec<Choice>,
    pub efforts: Vec<Choice>,
    pub speeds: Vec<Choice>,
    pub permissions: Vec<Choice>,
    pub model: String,
    pub effort: String,
    pub speed: String,
    pub access: String,
    pub error: String,
    pub toast: String,
    /// 只接受 system、light、dark。
    pub theme: String,
    /// 未设定（0）使用原版 260 逻辑像素。
    pub rail_width: f32,
    pub folded: bool,
    pub search_results: Vec<Thread>,
    pub searching: bool,
    pub sheet: Option<Sheet>,
    pub prompt: Option<Prompt>,
    /// 后端要求窗口退出时置真。窗口收到此标志前绝不因 Action::Close 自动销毁。
    pub quit: bool,
    /// 初次打开或切换后请求滚到底部；壳消费后清空。
    pub scroll_end: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// 首次成功向窗口绘制后发送一次。
    FirstPaint,
    /// 仅用户显式按粘贴，且系统剪贴板提供图像格式时触发。
    PasteImage,
    OpenImage(PathBuf),
    New,
    Back,
    Forward,
    Select(String),
    More,
    Older,
    Expand(String),
    Search(String),
    Pin(String),
    Archive(String),
    Project(String),
    ChooseFolder,
    Model(String),
    Effort(String),
    Speed(String),
    Access(String),
    Edited,
    Submit,
    Stop,
    Voice,
    CancelVoice,
    AddFiles,
    DropFiles(Vec<PathBuf>),
    RemoveFile(usize),
    /// 切换外观时传入 system、light 或 dark。
    Theme(String),
    Rail {
        folded: bool,
        width: f32,
    },
    Official,
    Skydive,
    Dot,
    Quota,
    Git,
    Settings,
    Skills,
    Plugins,
    Performance,
    Swarm,
    Update,
    /// 来自页面行或按钮，不解析为系统命令。
    Command(String),
    CloseSheet,
    Respond {
        id: String,
        accepted: bool,
        answers: Vec<(String, String)>,
    },
    /// 后端检查任务与未完成请求后设置 quit=true 或显示确认。
    Close,
}
