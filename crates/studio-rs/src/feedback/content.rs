//! 本机反馈预览。仅处理输入框里的文字，保留路径后面的故障描述。不扫描项目、聊天或日志。
use crate::{Res, V, digest, json};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

fn pattern(s: &str) -> Regex {
    Regex::new(s).expect("反馈脱敏规则为固定表达式")
}
static HEAD: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:file://|(?:\\\\\?\\)?[a-z]:[\\/]|\\\\[^\\/\s]+[\\/]|/(?:Users|home|Volumes|private|tmp|var|mnt|opt|root|storage)/|~/)",
    )
});
static EXT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)\.[a-z0-9][a-z0-9_-]{0,15}(?:\.[a-z0-9_-]{1,14})*"));
static PHRASE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\s+(?:调整|打开|关闭|点击|保存|删除|复制|导出|导入|依然|在|有|无法|不能|会|没有|时|显示|提示|报错|闪退|经常|偶尔|失效|切换|变成|出现|不见|遇到|消失|执行|重启|加载|弹窗|预览|发现|之后|后续|和|再次|文件|works?\b|fails?\b|is\b|when\b|cannot\b|does\b|after\b)",
    )
});
static FILTERS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    vec![
        (pattern(r"(?i)FB1-[\w-]{24,}"), "[查询码]"),
        (
            pattern(r"(?i)[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}"),
            "[会话编号]",
        ),
        (pattern(r"(?i)Bearer\s+[a-z0-9+_.~/-]+=*"), "[凭据]"),
        (
            pattern(r"(?i)(?:sk-|gh[pousr]_|github_pat_|AKIA)[a-z0-9_./+=-]{8,}"),
            "[密钥]",
        ),
        (
            pattern(
                r#"(?i)((?:api[_-]?key|(?:access[_-]?|refresh[_-]?)?token|password|passwd|authorization|secret|cookie|密码|密钥|令牌)["']?\s*[:=：]\s*)[^\s,，;；]+"#,
            ),
            "$1[已隐藏]",
        ),
        (
            pattern(r"(?i)[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}"),
            "[邮箱]",
        ),
        (pattern(r"(?:\+?86[- ]?)?1[3-9][0-9]{9}"), "[手机号]"),
    ]
});

fn last_component(part: &str) -> usize {
    let i = part.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let leaf = &part[i..];
    for ext in EXT.find_iter(leaf) {
        if leaf[ext.end()..].chars().next().is_none_or(|c| {
            c.is_whitespace() || ".：:!?".contains(c) || ('\u{3400}'..='\u{9fff}').contains(&c)
        }) {
            return i + ext.end();
        }
    }
    i + PHRASE
        .find(leaf)
        .map_or_else(|| leaf.trim_end().len(), |m| m.start())
}
fn closing(c: char) -> Option<char> {
    Some(match c {
        '“' => '”',
        '‘' => '’',
        '「' => '」',
        '『' => '』',
        '《' => '》',
        '(' => ')',
        '（' => '）',
        '"' | '\'' | '\u{60}' => c,
        _ => return None,
    })
}
fn paths(text: &str) -> String {
    let (mut cursor, mut scan) = (0, 0);
    let mut out = String::with_capacity(text.len());
    while let Some(hit) = HEAD.find_at(text, scan) {
        let previous = text[..hit.start()].chars().next_back();
        if previous.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            scan = hit.end();
            continue;
        }
        let rest = &text[hit.end()..];
        let end = previous
            .and_then(closing)
            .and_then(|c| rest.find(c))
            .filter(|&n| !rest[..n].contains(['\n', '\r']))
            .unwrap_or_else(|| {
                let mut cut = rest
                    .find(|c| "\r\n\t\"“”‘’「」『』《》<>|，。；！？、）),;".contains(c))
                    .unwrap_or(rest.len());
                if let Some(next) = HEAD
                    .find_iter(&rest[..cut])
                    .find(|v| rest[..v.start()].ends_with(char::is_whitespace))
                {
                    cut = rest[..next.start()].trim_end().len()
                }
                last_component(&rest[..cut])
            });
        out.push_str(&text[cursor..hit.start()]);
        out.push_str("[本机路径]");
        cursor = hit.end() + end;
        scan = cursor;
    }
    out.push_str(&text[cursor..]);
    out
}

fn clean(s: &str) -> String {
    let mut text = paths(s.trim());
    for (rule, replacement) in FILTERS.iter() {
        if let std::borrow::Cow::Owned(next) = rule.replace_all(&text, *replacement) {
            text = next
        }
    }
    text
}
fn check(s: &str, max: usize, single: bool) -> Res<()> {
    if s.chars().count() > max
        || s.chars().any(|c| {
            c.is_control() && !matches!(c, '\n' | '\t')
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        || single && s.contains(['\n', '\t', '\u{2028}', '\u{2029}'])
    {
        return Err("反馈文字过长或包含不支持的控制字符。".into());
    }
    Ok(())
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Letter {
    pub kind: String,
    pub title: String,
    pub body: String,
}
impl Letter {
    pub fn parse(a: &V) -> Res<Self> {
        let field = |name: &str, default: &str| match a.get(name) {
            Some(v) => v
                .as_str()
                .map(str::to_owned)
                .ok_or("反馈字段应为文字。".to_string()),
            None => Ok(default.to_owned()),
        };
        let kind = field("kind", "other")?;
        let title = field("title", "")?;
        let body = field("body", "")?.replace("\r\n", "\n");
        check(&title, 100, true)?;
        check(&body, 4000, false)?;
        if !matches!(
            kind.as_str(),
            "style" | "performance" | "usage" | "interface" | "feature" | "other" | "bug"
        ) {
            return Err("请选择支持的反馈类型。".into());
        }
        Ok(Self { kind, title, body })
    }
    pub fn display(&self) -> Res<Self> {
        let body = clean(&self.body);
        if body.is_empty() {
            return Err("请先写一句要反馈的问题。".into());
        }
        let mut title = clean(&self.title);
        if title.is_empty() {
            title = body
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(72)
                .collect::<String>()
                .trim()
                .to_owned();
        }
        check(&title, 100, true)?;
        check(&body, 4000, false)?;
        Ok(Self {
            kind: self.kind.clone(),
            title,
            body,
        })
    }
    pub fn blocked(&self) -> bool {
        let text = format!("{}\n{}", self.title, self.body).to_ascii_lowercase();
        text.contains("-----begin ")
            || text.contains("private key-----")
            || text.contains("data:image/")
            || text.contains("data:application/")
            || !self.body.chars().any(char::is_alphanumeric)
            || self.body.split_whitespace().count() == 1
                && (self.body.starts_with("https://") || self.body.starts_with("http://"))
    }
    pub fn digest(&self, service: &str) -> String {
        // 保留 Studio 旧凭条的产品标识，服务升级后仍复用原本的查询码。
        digest(
            json!([
                "studio.feedback.v1",
                service,
                self.kind,
                self.title,
                self.body
            ])
            .to_string(),
        )
    }
    pub fn markdown(&self) -> String {
        let kind = match self.kind.as_str() {
            "style" => "回答风格",
            "performance" => "卡顿或内存",
            "usage" => "用量",
            "interface" => "界面与安装",
            "feature" => "功能建议",
            "bug" => "问题报告",
            _ => "其他",
        };
        // 当成纯文字导出，不能把输入中的 HTML 或远程图片当作可执行的标记。
        let quote = |s: &str| s.lines().map(|s| format!("    {s}\n")).collect::<String>();
        let title = if self.body.lines().next() == Some(self.title.as_str()) {
            String::new()
        } else {
            format!("## 标题\n\n{}\n", quote(&self.title))
        };
        format!(
            "# Codex Studio 反馈\n\n类型：{kind}\n\n{title}## 内容\n\n{}",
            quote(&self.body)
        )
    }
}
