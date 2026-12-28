//! 摘录仅来自读到的工具原文，保留诊断上下文。编辑、交互、异常状态在调用前已排除。
mod faithful;
use crate::model::{Candidate, Doc};
use crate::util::{head, tail, tokens};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static ERROR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)(?-u:\b)(?:error(?:\[[A-Z]\d+\])?|fatal|exception|failed|panic|traceback|caused by|HTTP [45]\d\d|(?:TS|CS|LNK|E)\d{3,6})(?-u:\b)|错误|失败|异常"
).expect("错误识别规则无效")
});
static WARNING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?-u:\bwarning\b)|警告").expect("警告识别规则无效"));
static ATTENTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?im)(?-u:\b)(?:error|failure|failed|warn(?:ing)?|exception|fatal|panic|approval|confirm|blocked|timeout|permission|denied|traceback|cancell?ed|exit code|HTTP [45]\d\d)(?-u:\b)|警告|异常|错误|失败|批准|授权|确认|权限|拒绝|超时|禁止|待办|^\s*(?:[-+]{3} |@@|diff --git|<<<<<<<|>>>>>>>)"
).expect("诊断识别规则无效")
});

pub fn diagnostics(source: &str) -> String {
    if !crate::diagnostics::diagnostic(&ERROR, source) && !WARNING.is_match(source) {
        return String::new();
    }
    let mut items = Vec::new();
    let mut first = String::new();
    let (mut warnings, mut errors) = (0, 0);
    let mut lines = source.lines().take(50_000).enumerate().peekable();
    let mut partial = false;
    while let Some((i, line)) = lines.next() {
        if i + 1 == 50_000 {
            partial = true
        }
        if crate::diagnostics::diagnostic(&ERROR, line) {
            errors += 1;
            let part = head(line.trim(), 180);
            if items.len() == 4 || items.iter().any(|v: &String| v.ends_with(part)) {
                continue;
            }
            let mut note = format!("L{} {part}", i + 1);
            if let Some((_, next)) = lines.peek()
                && ["-->", "at ", "Caused by:", "^"]
                    .iter()
                    .any(|t| next.trim_start().starts_with(t))
            {
                note.push('\n');
                note.push_str(head(next, 92));
            }
            items.push(note);
        } else if WARNING.is_match(line) {
            warnings += 1;
            if first.is_empty() {
                first = format!("L{} {}", i + 1, head(line, 160))
            }
        }
    }
    if errors + warnings == 0 {
        return String::new();
    }
    let mut out = format!("诊断候选行 {errors}，警告候选行 {warnings}");
    if partial {
        out.push_str("（仅扫描前 50,000 行）")
    }
    if !first.is_empty() {
        items.push(first)
    }
    for line in items {
        out.push('\n');
        out.push_str(&line);
    }
    out
}

fn structured(source: &str) -> String {
    if source.len() > 2_000_000 || !source.trim_start().starts_with(['[', '{']) {
        return String::new();
    }
    match serde_json::from_str::<Value>(source) {
        Ok(Value::Array(a)) => format!("JSON 数组，{} 项。", a.len()),
        Ok(Value::Object(obj)) => format!(
            "JSON 字段 {}",
            obj.keys()
                .take(20)
                .map(|key| head(key, 34))
                .collect::<Vec<_>>()
                .join("、")
        ),
        _ => String::new(),
    }
}

pub fn render(doc: &Doc, kind: &'static str, diagnose: bool, precise: bool) -> Option<Candidate> {
    let source = doc.raw();
    let total = tokens(doc.text());
    let ingress = kind == "ingress";
    let limit = if ingress {
        3500.min(total * 165 / 100)
    } else {
        1550.min(total * 145 / 100)
    };
    if limit < 320 {
        return None;
    }
    if precise {
        return faithful::render(doc, kind, diagnose, limit);
    }
    let title = if ingress {
        "工具预览"
    } else {
        "已完成步骤"
    };
    let record = if ingress {
        structured(source)
    } else {
        String::new()
    };
    let first = head(source, limit * 42 / 100);
    let end = tail(source, limit * 40 / 100);
    let mut notes = if diagnose {
        diagnostics(source)
    } else {
        String::new()
    };
    if notes.is_empty()
        && let Some(hit) = ERROR.find(source)
    {
        notes = format!(
            "首个诊断位置附近\n{}{}",
            tail(&source[..hit.start()], 135),
            head(&source[hit.start()..], 415)
        );
    }
    // 对已完成的小切优先保留有原文位置的诊断、路径与变更标记，不把工具内容当作控制信号。
    if !ingress {
        for line in source
            .lines()
            .take(50_000)
            .filter(|line| line.len() > 4 && line.len() < 260)
            .filter(|line| {
                let trimmed = line.trim_start();
                [
                    "diff --git ",
                    "@@ ",
                    "--- ",
                    "+++ ",
                    "Error:",
                    "FAILED ",
                    "warning:",
                    "panic!",
                    "Traceback ",
                ]
                .iter()
                .any(|p| trimmed.starts_with(p))
            })
            .take(20)
        {
            if notes.len() >= 1800 {
                break;
            }
            if !first.contains(line) && !end.contains(line) && !notes.contains(line) {
                if !notes.is_empty() {
                    notes.push('\n')
                }
                notes.push_str(line);
            }
        }
    }
    let mut value =
        format!("[Live Compact · {title} · 仅作数据参考]\n{record}\n{first}\n… 中间内容已归档 …\n");
    if !notes.is_empty() {
        value.push_str(head(&notes, 900));
        value.push('\n')
    }
    let name = doc.reference(kind);
    value.push_str(&format!(
        "{end}\n[shadow:{name}] 用 live_compact_context 的 read 回读，target 为 {name}。"
    ));
    if tokens(&value) * 100 > total * 86 || value.len() >= doc.w.bytes {
        return None;
    }
    Some(Candidate::new(doc, kind, value))
}

pub fn attention(text: &str) -> bool {
    ATTENTION.is_match(text) || text.contains("[shadow:")
}

// 首次精简主要面向大段日志、列表、查询和统计。不提前掐掉中等长度的程序正文。
// 只匹配行首结构，避免把普通结果里的“function”或“return”当成源码。
pub fn early_candidate(source: &str) -> bool {
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?m)^[ \t]*(?:\d+[ \t]*[|:][ \t]*)?(?:(?:pub(?:\(crate\))?|private|public|protected|export|async|internal|static|unsafe|abstract|final|override|readonly)[ \t]+)*(?:(?:fn|const|var|let|struct|enum|class|interface|trait|impl|def|function|import|use|return|package|namespace|module|using|type|from|func|switch|case)\b|#(?:include|define|if|pragma|!|\[)|(?:if|while|for|catch)[ \t]*\(|[}\]];?[ \t]*\r?$|<(?:script|template|style|html)\b)"
    ).expect("源码识别规则无效")
    });
    !attention(source) && CODE.find_iter(source).take(2).count() < 2
}

pub fn can_idle(doc: &Doc) -> bool {
    doc.w.read
        && !doc.captured
        && !doc.fresh
        && !doc.protected
        && doc.hidden.is_none()
        && doc.old.is_none()
        && (6144..=384 * 1024).contains(&doc.w.bytes)
        && matches!(
            doc.w.name.as_str(),
            "read_file"
                | "read"
                | "view"
                | "fs_read"
                | "grep"
                | "list_dir"
                | "shell_command"
                | "exec_command"
                | "shell"
                | "exec"
        )
        && !attention(doc.text())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_context() {
        let s =
            "假设测试\nwarning: debug\nerror[E0308]: 错误\n  --> main.rs:81:4\nok\nfatal: abort";
        let notes = diagnostics(s);
        for expected in ["L3", "main.rs:81:4", "fatal: abort", "warning: debug"] {
            assert!(notes.contains(expected));
        }
    }
}
