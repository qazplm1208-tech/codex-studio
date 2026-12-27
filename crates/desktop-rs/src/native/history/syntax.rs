//! 可见代码块的本地着色。只做线性分词，不解析或运行脚本；颜色范围使用 UTF-16 偏移。
use super::super::paint::{Canvas, Paragraph};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Keyword,
    Value,
    Number,
    Comment,
    Name,
    Op,
    Add,
    Remove,
    Patch,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    pub start: u32,
    pub len: u32,
    pub kind: Style,
}
pub fn paint(c: &Canvas, layout: &Paragraph, language: &str, dark: bool) {
    let src = &*layout.source;
    if language.is_empty() || src.is_empty() {
        return;
    }
    c.highlight(layout, &tokens(src, language), dark)
}
fn keyword(id: &str) -> bool {
    matches!(
        id,
        "fn" | "use"
            | "if"
            | "let"
            | "pub"
            | "mut"
            | "return"
            | "as"
            | "for"
            | "loop"
            | "match"
            | "mod"
            | "while"
            | "move"
            | "impl"
            | "where"
            | "break"
            | "continue"
            | "true"
            | "false"
            | "unsafe"
            | "static"
            | "struct"
            | "enum"
            | "trait"
            | "crate"
            | "else"
            | "self"
            | "const"
            | "class"
            | "namespace"
            | "type"
            | "await"
            | "async"
            | "function"
            | "export"
            | "default"
            | "import"
            | "from"
            | "def"
            | "in"
            | "print"
            | "lambda"
            | "pass"
            | "with"
            | "asyncio"
            | "public"
            | "private"
            | "final"
            | "new"
            | "null"
            | "var"
            | "void"
            | "int"
            | "char"
            | "float"
            | "double"
            | "bool"
            | "this"
            | "protected"
            | "switch"
            | "case"
            | "try"
            | "do"
            | "catch"
            | "throw"
            | "fi"
            | "done"
            | "then"
            | "elif"
            | "echo"
            | "SELECT"
            | "INNER"
            | "WHERE"
            | "JOIN"
            | "FROM"
            | "LIMIT"
            | "AND"
            | "OR"
            | "INSERT"
            | "GROUP"
            | "AS"
            | "BY"
            | "ORDER"
            | "UPDATE"
    )
}
fn tokens(source: &str, language: &str) -> Vec<Token> {
    let lang = language.trim().to_ascii_lowercase();
    let diff = matches!(lang.as_str(), "diff" | "patch");
    let hash = matches!(
        lang.as_str(),
        "python" | "py" | "shell" | "bash" | "sh" | "yaml" | "ps1" | "powershell" | "rb" | "toml"
    );
    let sql = lang == "sql";
    let txt = source.as_bytes();
    let mut out = Vec::with_capacity(64);
    let mut start = 0;
    let mut pos = 0;
    while pos < txt.len() && out.len() < 2700 {
        let head = pos;
        let ch = txt[pos];
        let line = |c: u8| (head == 0 || txt[head - 1] == b'\n') && ch == c;
        let kind = if diff && (line(b'+') || line(b'-') || line(b'@')) {
            while pos < txt.len() && txt[pos] != b'\n' {
                pos += 1
            }
            Some(match ch {
                b'+' => Style::Add,
                b'-' => Style::Remove,
                _ => Style::Patch,
            })
        } else if txt[head..].starts_with(b"//")
            || hash && ch == b'#'
            || sql && txt[head..].starts_with(b"--")
        {
            while pos < txt.len() && txt[pos] != b'\n' {
                pos += 1
            }
            Some(Style::Comment)
        } else if matches!(ch, b'"' | b'\'' | 96) {
            pos += 1;
            while pos < txt.len() && txt[pos] != b'\n' {
                let q = txt[pos];
                pos += 1;
                if q == b'\\' && pos < txt.len() {
                    pos += 1
                } else if q == ch {
                    break;
                }
            }
            Some(Style::Value)
        } else if ch.is_ascii_digit() {
            pos += 1;
            while pos < txt.len()
                && (txt[pos].is_ascii_alphanumeric() || matches!(txt[pos], b'.' | b'_'))
            {
                pos += 1
            }
            Some(Style::Number)
        } else if ch.is_ascii_alphabetic() || matches!(ch, b'_' | b'$') {
            pos += 1;
            while pos < txt.len()
                && (txt[pos].is_ascii_alphanumeric() || matches!(txt[pos], b'_' | b'$'))
            {
                pos += 1
            }
            Some(if keyword(&source[head..pos]) {
                Style::Keyword
            } else {
                Style::Name
            })
        } else {
            pos += source[head..].chars().next().map_or(1, char::len_utf8);
            if matches!(ch, b'=' | b'+' | b'-' | b'*' | b'!' | b'&' | b'?') {
                Some(Style::Op)
            } else {
                None
            }
        };
        let len = source[head..pos].encode_utf16().count() as u32;
        if let Some(kind) = kind {
            out.push(Token { start, len, kind })
        }
        start += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ascii_and_chinese_code_ranges() {
        let s = "let x_1 = \"测试🙂\"; // 末尾\nlet a = 23u64;";
        let seq = tokens(s, "rust");
        let chars: Vec<_> = s.encode_utf16().collect();
        for t in &seq {
            assert!(
                String::from_utf16(&chars[t.start as usize..(t.start + t.len) as usize]).is_ok()
            )
        }
        assert_eq!(seq[0].kind, Style::Keyword);
        assert_eq!(seq[3].kind, Style::Value);
        assert_eq!(seq[4].kind, Style::Comment);
        assert_eq!(seq.last().unwrap().kind, Style::Number);
        assert!(tokens(&"let x = 5;".repeat(6000), "rust").len() <= 2700)
    }
}
