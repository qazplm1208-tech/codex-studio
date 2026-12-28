//! 有界缓存按会话、调用号、引擎指纹、字节数复用原文。
//! 回读和写后复核总是解密数据库原件，缓存只加速已匹配的普通投影。
use crate::model::{Previous, Wire};
use crate::util::{Error, Result, hash, head, tail, valid_id, valid_sig};
use crate::vault::Vault;
use regex::Regex;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

pub const MAX_TOTAL: usize = 16 * 1024 * 1024;
const BANK_LIMIT: usize = 32 * 1024 * 1024;
const RETAIN: Duration = Duration::from_secs(180);

static CONTROL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?im)^(?:Script (?:running|failed|error)|Process running with session|Command failed|(?:权限|授权|审批)(?:请求|确认)|Waiting for (?:input|approval)|工具执行失败|Traceback \(most recent call last\):|\[stderr\])|"(?:requires_approval|requires_confirmation)"\s*:\s*true"#
).expect("状态识别规则无效")
});
static CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?im)(?:^(?:Process exited with code |Exit code:\s*|exit_code=\s*)|"(?:exit_code|exitCode)"\s*:\s*|\[(?:exit code:|Command finished with exit code)\s*)(-?\d+)"#
).expect("执行状态规则无效")
});

pub fn restricted(text: &str) -> bool {
    text.contains('\0')
        || CONTROL.is_match(text)
        || CODE
            .captures_iter(text)
            .any(|c| c[1].parse::<i64>() != Ok(0))
}

pub fn excluded(name: &str) -> bool {
    matches!(
        name,
        "live_compact_context"
            | "studio_background"
            | "studio_read"
            | "apply_patch"
            | "write"
            | "edit"
            | "update_plan"
            | "request_user_input"
            | "request_user_input_async"
            | "send_message_to_user_async"
            | "spawn_agent"
            | "send_input"
            | "wait"
            | "close_agent"
            | "resume_agent"
            | "turn_diff"
            | "request_permissions"
            | "untrusted_input"
            | "guardian"
            | "request_approval"
    )
}

struct Memo {
    reference: String,
    kind: String,
    cipher: Vec<u8>,
    preview: Rc<String>,
    phase: Option<crate::checkpoint::Link>,
}

pub struct Segment {
    pub text: String,
    pub digest: String,
    pub restricted: bool,
    unresolved: std::cell::OnceCell<bool>,
    pub(crate) index: std::cell::OnceCell<Option<crate::delta::LineMap>>,
    checked: RefCell<Option<Memo>>,
    stamp: Cell<u64>,
    touched: Cell<Instant>,
}

impl Segment {
    fn new(text: String) -> Self {
        Self {
            digest: hash(&text),
            restricted: restricted(&text),
            unresolved: std::cell::OnceCell::new(),
            index: std::cell::OnceCell::new(),
            text,
            checked: RefCell::new(None),
            stamp: Cell::new(0),
            touched: Cell::new(Instant::now()),
        }
    }
    // 按原文指纹复用一次识别结果。这里只读驻留文本，不为核对待办另开归档。
    pub fn unresolved(&self) -> bool {
        *self
            .unresolved
            .get_or_init(|| crate::checkpoint::unresolved(&self.text))
    }

    fn bytes(&self) -> usize {
        self.text.len()
            + self
                .index
                .get()
                .and_then(Option::as_ref)
                .map_or(0, crate::delta::LineMap::bytes)
            + self
                .checked
                .borrow()
                .as_ref()
                .map_or(0, |m| m.cipher.len() + m.preview.len())
    }
    pub fn previous(&self, vault: &Vault, thread: &str, id: &str) -> Result<Option<Previous>> {
        let Some(row) = vault.by_id(thread, id, &self.digest)? else {
            self.checked.replace(None);
            return Ok(None);
        };
        if let Some(m) = self.checked.borrow().as_ref()
            && m.reference == row.name
            && m.kind == row.kind
            && row.source == self.digest
            && m.cipher == row.payload
        {
            return Ok(Some(Previous {
                name: row.name,
                kind: row.kind,
                preview: m.preview.clone(),
                raw: None,
                phase: m.phase.clone(),
            }));
        }
        let body = row.decode(&vault.key, thread)?;
        let preview = Rc::new(body.preview);
        let raw = if self.text == body.raw {
            None
        } else {
            Some(Rc::new(body.raw))
        };
        let cached = if raw.is_none()
            && row.source == self.digest
            && row.payload.len() + preview.len() <= 192 * 1024
        {
            Some(Memo {
                reference: row.name.clone(),
                kind: row.kind.clone(),
                cipher: row.payload,
                preview: preview.clone(),
                phase: body.phase.clone(),
            })
        } else {
            None
        };
        self.checked.replace(cached);
        Ok(Some(Previous {
            name: row.name,
            kind: row.kind,
            preview,
            raw,
            phase: body.phase,
        }))
    }
}

pub struct Input {
    pub row: Wire,
    pub segment: Rc<Segment>,
}

pub enum Packet {
    Missing(Vec<usize>),
    Ready(Vec<Input>, Value, bool),
}

#[derive(Default)]
pub struct Bank {
    data: HashMap<String, Rc<Segment>>,
    order: VecDeque<(String, u64)>,
    serial: u64,
    captured: HashMap<String, (Rc<String>, Instant)>,
}

impl Bank {
    pub fn discard(&mut self, thread: &str) {
        let prefix = format!("{thread}/");
        self.data.retain(|k, _| !k.starts_with(&prefix));
        self.order.retain(|(k, _)| !k.starts_with(&prefix));
        self.captured.retain(|k, _| !k.starts_with(&prefix));
    }

    pub fn capture(&mut self, thread: &str, rows: Vec<Wire>) {
        let time = Instant::now();
        // 单批已超过容量时只保留最后的分段，不要先插入再逐项扫描最旧键。
        // 清空旧捕获可避免先前同名工具被误作本批较早分段的完整来源。
        let skip = rows.len().saturating_sub(64);
        if skip > 0 {
            self.captured.clear();
        }
        for mut row in rows.into_iter().skip(skip) {
            if !valid_id(&row.id) {
                continue;
            }
            let Some(raw) = row.text.take() else { continue };
            let k = format!("{thread}/{}", row.id);
            self.captured.remove(&k);
            if row.inherited {
                continue;
            }
            if raw.len() <= 12 * 1024 * 1024 {
                self.captured.insert(k, (Rc::new(raw), time));
            }
        }
        self.prune();
    }

    pub fn take(&mut self, thread: &str, id: &str, visible: &str) -> Option<Rc<String>> {
        let (text, touched) = self.captured.remove(&format!("{thread}/{id}"))?;
        if touched.elapsed() >= RETAIN {
            return None;
        }
        // 兼容引擎已截短但首尾仍能核对的结果；写后验证针对抓到的完整原件。
        if text.as_str() == visible
            || (text.len() > visible.len()
                && visible.len() >= 200
                && text.starts_with(head(visible, 100))
                && text.ends_with(tail(visible, 100)))
        {
            Some(text)
        } else {
            None
        }
    }

    pub fn prune(&mut self) {
        self.captured.retain(|_, (_, at)| at.elapsed() < RETAIN);
        let mut raw_size = self.captured.values().map(|(x, _)| x.len()).sum::<usize>();
        while raw_size > BANK_LIMIT || self.captured.len() > 64 {
            let Some((key, _)) = self.captured.iter().min_by_key(|(_, (_, stamp))| *stamp) else {
                break;
            };
            let key = key.clone();
            if let Some((text, _)) = self.captured.remove(&key) {
                raw_size -= text.len()
            }
        }
        let mut used = self.data.values().map(|s| s.bytes()).sum::<usize>();
        while let Some((key, tick)) = self.order.front() {
            if let Some(entry) = self.data.get(key)
                && entry.stamp.get() == *tick
            {
                if used <= BANK_LIMIT
                    && self.data.len() <= 10000
                    && entry.touched.get().elapsed() < RETAIN
                {
                    break;
                }
                used = used.saturating_sub(entry.bytes());
                self.data.remove(key);
            }
            self.order.pop_front();
        }
        if self.order.len() > self.data.len().saturating_mul(3) + 1024 {
            self.order
                .retain(|(key, tick)| self.data.get(key).is_some_and(|s| s.stamp.get() == *tick))
        }
    }

    pub fn hydrate(
        &mut self,
        thread: &str,
        wire: u8,
        round: u32,
        rows: Vec<Wire>,
        enabled: bool,
    ) -> Result<Packet> {
        self.scoped(thread, wire, round, rows, enabled, None)
    }

    // 子代理继承的历史不是它自己的工具结果。核对调用编号前不索取缺失正文，
    // 也不将这些内容作为当前线程的差分基线；真正投影还须核对原文指纹。
    pub fn scoped(
        &mut self,
        thread: &str,
        wire: u8,
        round: u32,
        rows: Vec<Wire>,
        enabled: bool,
        owned: Option<&HashSet<String>>,
    ) -> Result<Packet> {
        if !enabled {
            self.data.clear();
            self.order.clear();
        }
        self.prune();
        if rows.len() > 6000 {
            return Err(Error("分段数量超过限制"));
        }
        let mut requests = Vec::with_capacity(rows.len());
        let mut missing = Vec::new();
        let (mut joined, mut joined_count) = (0usize, 0usize);
        let (mut loaded, mut total, mut refill) = (0usize, 0usize, false);
        for (index, mut r) in rows.into_iter().enumerate() {
            if wire != 2 {
                r.bytes = r.text.as_ref().map_or(0, String::len)
            }
            if r.id.len() > 270
                || r.name.len() > 768
                || r.source.len() > 128
                || r.signature.len() > 128
                || r.bytes == 0
                || r.bytes > MAX_TOTAL
                || (wire == 2 && (r.index != index || !valid_sig(&r.signature)))
            {
                return Err(Error("工具分段信息无效"));
            }
            total += r.bytes;
            if total > MAX_TOTAL {
                return Err(Error("工具输入超过容量"));
            }
            // 继承历史不是子线程的工具结果。不得索取其正文、写入原件或用作差分基线。
            if owned.is_some() && r.inherited {
                self.captured.remove(&format!("{thread}/{}", r.id));
                continue;
            }
            // inline 只来自本轮内核在比对原件后的标记。缺字节、旧协议或过大时宁可保留原文。
            if r.inline {
                joined += r.bytes;
                joined_count += 1;
                if wire != 2
                    || !(1024..=64 * 1024).contains(&r.bytes)
                    || r.text.is_none()
                    || joined_count > 64
                    || joined > 512 * 1024
                {
                    return Err(Error("同批原件的数量、长度或来源不符"));
                }
            }
            if let Some(owned) = owned
                && !r.inline
                && !owned.contains(&r.id)
                && !self.captured.contains_key(&format!("{thread}/{}", r.id))
            {
                if let Some(s) = r.text {
                    if s.len() != r.bytes {
                        return Err(Error("分段长度不符"));
                    }
                    loaded += r.bytes;
                }
                continue;
            }
            let entry = format!("{thread}/{}/{}/{}", r.id, r.signature, r.bytes);
            let data = if let Some(text) = r.text.take() {
                if text.len() != r.bytes {
                    return Err(Error("分段长度不符"));
                }
                loaded += text.len();
                refill |= r.round < round;
                if let Some(old) = self.data.get(&entry)
                    && old.text == text
                {
                    old.clone()
                } else {
                    Rc::new(Segment::new(text))
                }
            } else if let Some(old) = self.data.get(&entry) {
                old.clone()
            } else {
                missing.push(index);
                continue;
            };
            requests.push((
                entry,
                Input {
                    row: r,
                    segment: data,
                },
            ));
        }
        // 缺项只要求引擎补发；不消费 capture，不可发生部分归档或替换。
        if !missing.is_empty() {
            return Ok(Packet::Missing(missing));
        }
        let now = Instant::now();
        let mut out = Vec::with_capacity(requests.len());
        for (entry, doc) in requests {
            if wire == 2 && enabled {
                self.serial = self.serial.wrapping_add(1);
                doc.segment.stamp.set(self.serial);
                doc.segment.touched.set(now);
                self.data.insert(entry.clone(), doc.segment.clone());
                self.order.push_back((entry, self.serial));
            }
            out.push(doc);
        }
        self.prune();
        let stats = if wire == 2 {
            let mut summary = json!({"loaded":loaded,"total":total,"reused":total-loaded});
            if joined > 0 {
                summary["joined"] = json!(joined);
            }
            summary
        } else {
            Value::Null
        };
        Ok(Packet::Ready(out, stats, refill && wire == 2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{Body, Write};

    #[test]
    fn verified_preview_reuse_and_external_changes() {
        let dir = tempfile::tempdir().unwrap();
        let db = Vault::open(&dir.path().join("live-compact")).unwrap();
        let (thread, id, name) = ("sample", "local", "delta:10000000000000000000");
        let doc = Segment::new("需要写后验证原文。".repeat(1200));
        let tx = db.transaction().unwrap();
        db.ensure(thread).unwrap();
        db.write(
            thread,
            Write {
                name,
                id,
                tool: "read_file",
                kind: "delta",
                visible: &doc.digest,
                raw: &doc.text,
                preview: "旧预览",
                before: 9000,
            },
        )
        .unwrap();
        tx.commit().unwrap();
        let lookup = || doc.previous(&db, thread, id).unwrap().unwrap().preview;
        let before = lookup();
        assert!(Rc::ptr_eq(&before, &lookup()), "未更新的预览应复用内存");
        let updated = db
            .key
            .pack(
                &Body {
                    raw: doc.text.clone(),
                    preview: "更新的预览".into(),
                    phase: None,
                },
                &format!("{thread}/{name}"),
            )
            .unwrap();
        let update = |data: &[u8]| {
            db.db
                .execute(
                    "UPDATE archive SET payload=? WHERE thread=? AND ref=?",
                    rusqlite::params![data, thread, name],
                )
                .unwrap()
        };
        assert_eq!(update(&updated), 1);
        let next = lookup();
        assert!(!Rc::ptr_eq(&before, &next));
        assert_eq!(next.as_str(), "更新的预览");
        assert!(doc.bytes() > doc.text.len());
        assert_eq!(update(&updated[..7]), 1);
        assert!(doc.previous(&db, thread, id).is_err());
        assert!(db.read(thread, &json!({"target":name}), false).is_err());
        assert_eq!(update(&updated), 1);
        assert_eq!(lookup().as_str(), "更新的预览");
        assert!(doc.previous(&db, "other", id).unwrap().is_none());
        assert_eq!(doc.bytes(), doc.text.len());
    }

    #[test]
    fn captured_original_is_not_consumed_by_partial_batch() {
        let mut data = Bank::default();
        let text = "工具原文。".repeat(100);
        let row = |id: &str, index, include| Wire {
            id: id.to_owned(),
            index,
            bytes: text.len(),
            signature: "a".repeat(32),
            text: if include { Some(text.clone()) } else { None },
            ..Default::default()
        };
        data.capture("t", vec![row("tool", 0, true)]);
        let answer = data
            .hydrate(
                "t",
                2,
                2,
                vec![row("tool", 0, true), row("unknown", 1, false)],
                true,
            )
            .unwrap();
        assert!(matches!(answer,Packet::Missing(ref missing) if missing==&[1]));
        assert!(data.data.is_empty());
        assert_eq!(data.take("t", "tool", &text).unwrap().as_str(), text);
        data.hydrate("t", 2, 2, vec![row("tool", 0, true)], true)
            .unwrap();
        data.hydrate("t", 2, 2, vec![row("tool", 0, false)], true)
            .unwrap();
        for v in data.data.values() {
            v.touched
                .set(Instant::now() - RETAIN - Duration::from_millis(1));
        }
        data.prune();
        assert!(data.data.is_empty() && data.order.is_empty());
    }

    #[test]
    fn reject_partial_or_failed_output() {
        for state in [
            "Script running with cell ID 4",
            "Script failed",
            "Exit code: 1",
            "Traceback (most recent call last):",
            "Command failed",
            r#"{"exit_code":11}"#,
            "等待审批\n权限请求",
            "Process running with session ID 123",
            "[stderr]",
        ] {
            assert!(restricted(state), "未保护的状态：{state}");
        }
        assert!(!restricted("Process exited with code 0\nOutput:\n内容"));
    }
}
