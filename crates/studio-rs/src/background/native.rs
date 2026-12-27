//! UI Automation 独立多线程单元。关闭自动聚焦，只调用控件明确提供的语义模式。
pub(crate) use super::targets::{choose, options};
use super::{
    authorization,
    targets::{self, Target},
};
use crate::{App, Res, V, id, json, string};
use std::time::{Duration, Instant};
use windows::Win32::{Foundation::HWND, System::Com::*, UI::Accessibility::*};
use windows::core::BSTR;

const UNSUPPORTED: &str = "此控件没有可用的后台模式或已失效，未改用真实键鼠。";
struct Apartment;
impl Apartment {
    fn enter() -> Res<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|_| "无法创建后台控件线程。")?
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
type Element = IUIAutomationElement;
struct Entry {
    id: String,
    el: Element,
}
pub(super) struct Desktop {
    client: IUIAutomation2,
    refs: Vec<Entry>,
    grant: V,
    // 所有接口必须在退出 COM 单元前释放。
    _apartment: Apartment,
}
fn label(el: &Element) -> String {
    unsafe { el.CurrentName() }
        .ok()
        .map(|s| {
            s.to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(140)
                .collect()
        })
        .unwrap_or_default()
}
fn safe(el: &Element, target: &Target) -> bool {
    unsafe {
        el.CurrentProcessId().ok() == Some(target.pid as i32)
            && el.CurrentIsPassword().is_ok_and(|b| !b.as_bool())
            && el.CurrentIsOffscreen().is_ok_and(|b| !b.as_bool())
    }
}
#[allow(non_upper_case_globals)]
fn kind(el: &Element) -> &'static str {
    match unsafe { el.CurrentControlType() }.ok() {
        Some(UIA_ButtonControlTypeId) => "button",
        Some(UIA_CheckBoxControlTypeId) => "checkbox",
        Some(UIA_EditControlTypeId) => "edit",
        Some(UIA_RadioButtonControlTypeId) => "radio",
        Some(UIA_ListItemControlTypeId | UIA_DataItemControlTypeId) => "item",
        Some(UIA_TabItemControlTypeId) => "tab",
        Some(UIA_TreeItemControlTypeId) => "tree",
        Some(UIA_TextControlTypeId) => "text",
        Some(UIA_DocumentControlTypeId) => "document",
        _ => "",
    }
}
// 只读文档控件主动报告的可见范围。普通输入框、隐藏控件与口令字段不取值。
fn visible_text(el: &Element, lines: &mut Vec<String>) -> bool {
    let Ok(pattern) =
        (unsafe { el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) })
    else {
        return false;
    };
    let Ok(ranges) = (unsafe { pattern.GetVisibleRanges() }) else {
        return false;
    };
    let n = unsafe { ranges.Length() }.unwrap_or_default();
    for i in 0..n.min(6) {
        let Ok(raw) = (unsafe { ranges.GetElement(i).and_then(|r| r.GetText(2400)) }) else {
            continue;
        };
        let raw = raw.to_string();
        for line in raw
            .split(['\r', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty() && !targets::protected(s))
        {
            if lines.len() >= 80 {
                return true;
            }
            lines.push(line.chars().take(200).collect());
        }
        if raw.encode_utf16().count() >= 2400 {
            return true;
        }
    }
    n > 6
}
fn traits(el: &Element, role: &str, item: &mut V) {
    unsafe {
        if role == "checkbox"
            && let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            && let Ok(state) = p.CurrentToggleState()
            && (state == ToggleState_On || state == ToggleState_Off)
        {
            item["checked"] = json!(state == ToggleState_On)
        }
        if matches!(role, "item" | "radio" | "tab" | "tree")
            && let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                UIA_SelectionItemPatternId,
            )
            && let Ok(state) = p.CurrentIsSelected()
        {
            item["selected"] = json!(state.as_bool())
        }
        if role == "tree"
            && let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            )
            && let Ok(s) = p.CurrentExpandCollapseState()
        {
            item["expanded"] = json!(s == ExpandCollapseState_Expanded)
        }
        if role == "edit"
            && !el
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|p| p.CurrentIsReadOnly())
                .is_ok_and(|v| !v.as_bool())
        {
            item["disabled"] = json!(true)
        }
    }
}
impl Desktop {
    pub fn open(ctx: &App, session: &str) -> Res<Self> {
        let grant = authorization::acquire(ctx, session)?;
        Self::new(grant)
    }
    fn new(grant: V) -> Res<Self> {
        targets::resolve(&grant["window"])?;
        let apartment = Apartment::enter()?;
        unsafe {
            let c: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                .map_err(|_| "Windows 未提供 UI Automation 2。")?;
            c.SetAutoSetFocus(false)
                .and_then(|_| c.SetConnectionTimeout(900))
                .and_then(|_| c.SetTransactionTimeout(1400))
                .map_err(|_| "无法启用后台控件保护。")?;
            if !c.AutoSetFocus().is_ok_and(|b| !b.as_bool()) {
                return Err("无法关闭自动聚焦，已停止。".into());
            }
            Ok(Self {
                client: c,
                refs: vec![],
                grant,
                _apartment: apartment,
            })
        }
    }
    pub fn matches(&self, ctx: &App) -> bool {
        if authorization::current(ctx, &self.grant, false).is_err() {
            return false;
        }
        if targets::resolve(&self.grant["window"]).is_err() {
            let _ = authorization::clear(ctx, string(&self.grant["session"]));
            return false;
        }
        true
    }
    pub fn inspect(&mut self, ctx: &App) -> Res<V> {
        authorization::current(ctx, &self.grant, false)?;
        let target = targets::resolve(&self.grant["window"])?;
        let client = &self.client;
        let root =
            unsafe { client.ElementFromHandle(HWND(target.hwnd)) }.map_err(|_| UNSUPPORTED)?;
        if !safe(&root, &target) {
            return Err("目标窗口无法安全读取。".into());
        }
        let walker = unsafe { client.ControlViewWalker() }.map_err(|_| UNSUPPORTED)?;
        let deadline = Instant::now() + Duration::from_millis(2300);
        let (mut refs, mut controls, mut lines) = (vec![], vec![], vec![]);
        let mut stack = vec![(root, 0usize)];
        let mut budget = 240usize;
        let (mut truncated, mut blocked) = (false, false);
        let editable = self.grant["interact"] == true;
        'visit: while let Some((parent, depth)) = stack.pop() {
            if depth > 14 {
                truncated = true;
                continue;
            }
            let mut cursor = unsafe { walker.GetFirstChildElement(&parent) };
            while let Ok(el) = cursor {
                if budget == 0
                    || Instant::now() >= deadline
                    || refs.len() >= 64
                    || lines.len() >= 80
                {
                    truncated = true;
                    break 'visit;
                }
                budget -= 1;
                cursor = unsafe { walker.GetNextSiblingElement(&el) };
                if !safe(&el, &target) {
                    continue;
                }
                let role = kind(&el);
                let title = label(&el);
                if targets::protected(&title) {
                    blocked = true;
                    continue;
                }
                if role != "edit" {
                    stack.push((el.clone(), depth + 1))
                }
                if role == "document" {
                    truncated |= visible_text(&el, &mut lines);
                    continue;
                }
                if role == "text" {
                    if !title.is_empty() && lines.last() != Some(&title) {
                        lines.push(title)
                    }
                    continue;
                }
                if role.is_empty() {
                    continue;
                }
                // 常见稳定布局先核对同一位置的引用。发生插入或移除时才查找其他位置。
                let same = |old: &Entry| {
                    unsafe { client.CompareElements(&old.el, &el) }.is_ok_and(|eq| eq.as_bool())
                };
                let ident = self
                    .refs
                    .get(refs.len())
                    .filter(|x| same(x))
                    .or_else(|| self.refs.iter().find(|x| same(x)))
                    .map(|e| e.id.clone())
                    .unwrap_or_else(|| format!("n{}", &id()[..12]));
                if refs.iter().any(|e: &Entry| e.id == ident) {
                    continue;
                }
                let mut item = json!({"id":ident,"role":role,"label":title});
                if !editable
                    || targets::blocked(&title)
                    || title.is_empty() && role != "edit"
                    || !unsafe { el.CurrentIsEnabled() }.is_ok_and(|b| b.as_bool())
                {
                    item["disabled"] = json!(true)
                }
                traits(&el, role, &mut item);
                controls.push(item);
                refs.push(Entry { id: ident, el })
            }
        }
        authorization::current(ctx, &self.grant, false)?;
        targets::resolve(&self.grant["window"])?;
        self.refs = refs;
        Ok(
            json!({"doc":self.grant["nonce"],"program":target.program,"interaction":editable,
                  "lines":lines,"controls":controls,"blocked":blocked,"truncated":truncated}),
        )
    }
    pub fn act(&self, ctx: &App, args: &V) -> Res<()> {
        let before = targets::foreground();
        let target = targets::resolve(&self.grant["window"])?;
        let el = &self
            .refs
            .iter()
            .find(|e| args["id"] == e.id)
            .ok_or(UNSUPPORTED)?
            .el;
        let role = kind(el);
        let name = label(el);
        if !safe(el, &target)
            || role != args["role"]
            || name != args["label"]
            || targets::blocked(&name)
            || self.grant["nonce"] != args["doc"]
            || !unsafe { el.CurrentIsEnabled() }.is_ok_and(|b| b.as_bool())
            || !unsafe { self.client.AutoSetFocus() }.is_ok_and(|b| !b.as_bool())
        {
            return Err("控件身份、聚焦策略或可用性已变化。".into());
        }
        let value = string(&args["value"]);
        let want = value == "true";
        let preflight = || -> Res<()> {
            authorization::current(ctx, &self.grant, true)?;
            targets::resolve(&self.grant["window"])?;
            if before == 0 || before != targets::foreground() {
                return Err("前台窗口发生变化，已停止。".into());
            }
            Ok(())
        };
        let result = unsafe {
            match (string(&args["action"]), role) {
                ("click", "button") => {
                    let p = el
                        .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                        .map_err(|_| UNSUPPORTED)?;
                    preflight()?;
                    p.Invoke()
                }
                ("fill", "edit") => {
                    let p = el
                        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        .map_err(|_| UNSUPPORTED)?;
                    if p.CurrentIsReadOnly().map_err(|_| UNSUPPORTED)?.as_bool() {
                        return Err("文本框只读。".into());
                    }
                    preflight()?;
                    p.SetValue(&BSTR::from(value))
                }
                ("check", "checkbox") => {
                    let p = el
                        .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                        .map_err(|_| UNSUPPORTED)?;
                    let state = p.CurrentToggleState().map_err(|_| UNSUPPORTED)?;
                    if state != ToggleState_On && state != ToggleState_Off {
                        return Err("不能切换三态控件。".into());
                    }
                    preflight()?;
                    if (state == ToggleState_On) == want {
                        Ok(())
                    } else {
                        p.Toggle()
                    }
                }
                ("select", "item" | "radio" | "tab" | "tree") => {
                    let p = el
                        .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                            UIA_SelectionItemPatternId,
                        )
                        .map_err(|_| UNSUPPORTED)?;
                    preflight()?;
                    p.Select()
                }
                ("expand", "tree") => {
                    let p = el
                        .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                            UIA_ExpandCollapsePatternId,
                        )
                        .map_err(|_| UNSUPPORTED)?;
                    preflight()?;
                    if want { p.Expand() } else { p.Collapse() }
                }
                _ => return Err(UNSUPPORTED.into()),
            }
        };
        if before != targets::foreground() || targets::resolve(&self.grant["window"]).is_err() {
            let _ = authorization::clear(ctx, string(&self.grant["session"]));
            return Err("目标或前台窗口变化，已撤销授权。上一步可能已生效，请勿重放。".into());
        }
        result.map_err(|_| "控件未确认操作结果，请重新核对。".into())
    }
}
