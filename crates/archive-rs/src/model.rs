//! 引擎的 JSON 行协议。只接收固定字段，绝不把请求中的额外字段当作内部校验凭据。
use crate::bank::Segment;
use crate::util::{hash, tokens};
use serde::{
    Deserialize, Deserializer,
    de::{Error as _, SeqAccess, Visitor},
};
use serde_json::Value;
use std::rc::Rc;

// 引擎 capture 只发送 1 KiB 以上的块，整批不超过 16 MiB。
// 读流时限制条数，避免一小行密集空对象先展开为数百万个 Wire。
fn bounded_rows<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<Wire>, D::Error> {
    const MAX_PARTS: usize = 16 * 1024;
    struct Entries;
    impl<'de> Visitor<'de> for Entries {
        type Value = Vec<Wire>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("有限数量的工具文本分段")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut rows: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::with_capacity(rows.size_hint().unwrap_or(0).min(MAX_PARTS));
            while let Some(item) = rows.next_element::<Wire>()? {
                if out.len() >= MAX_PARTS {
                    return Err(A::Error::custom("工具分段数量过多"));
                }
                out.push(item);
            }
            Ok(out)
        }
    }
    input.deserialize_seq(Entries)
}

// 只有 rows[*].text 需要大容量。结构化控制字段先在原始字节上检查，不展开异常嵌套数据。
fn bounded_metadata<'de, D: Deserializer<'de>>(input: D) -> Result<Value, D::Error> {
    let raw = <&serde_json::value::RawValue>::deserialize(input)?;
    if raw.get().len() > 64 * 1024 {
        return Err(D::Error::custom("归档控制参数过长"));
    }
    serde_json::from_str(raw.get()).map_err(|_| D::Error::custom("归档控制参数无效"))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Request {
    #[serde(rename = "type")]
    pub kind: String,
    pub thread: Option<String>,
    pub turn: Option<String>,
    pub wire: u8,
    pub agent: bool,
    pub checkpoint: bool,
    pub group: u32,
    pub round: u32,
    pub total: i64,
    pub window: Option<i64>,
    pub model: String,
    pub provider: Option<String>,
    pub host: Option<String>,
    #[serde(deserialize_with = "bounded_metadata")]
    pub budget: Value,
    #[serde(deserialize_with = "bounded_metadata")]
    pub usage: Value,
    #[serde(deserialize_with = "bounded_metadata")]
    pub latest_usage: Value,
    #[serde(deserialize_with = "bounded_rows")]
    pub rows: Vec<Wire>,
    #[serde(deserialize_with = "bounded_metadata")]
    pub arguments: Value,
    #[serde(deserialize_with = "bounded_metadata")]
    pub options: Value,
    #[serde(rename = "kind")]
    pub control: String,
    #[serde(deserialize_with = "bounded_metadata")]
    pub target: Value,
    #[serde(deserialize_with = "bounded_metadata")]
    pub offset: Value,
    #[serde(deserialize_with = "bounded_metadata")]
    pub limit: Value,
    #[serde(deserialize_with = "bounded_metadata")]
    pub column: Value,
    #[serde(deserialize_with = "bounded_metadata")]
    pub query: Value,
    #[serde(deserialize_with = "bounded_metadata")]
    pub start: Value,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Wire {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub group: u32,
    pub round: u32,
    pub prefix: Option<i64>,
    pub read: bool,
    // 仅信任本机派发层核对过的操作。旧请求缺省为 false，不能签发冷启动回放凭证。
    pub verified: bool,
    pub inline: bool,
    pub inherited: bool,
    pub failed: bool,
    pub signature: String,
    pub source: String,
    pub bytes: usize,
    pub text: Option<String>,
}

impl Wire {
    pub fn verified_read(&self) -> bool {
        self.verified
            && self.read
            && !self.failed
            && !self.inherited
            && crate::util::valid_sig(&self.source)
    }
}

pub struct Previous {
    pub name: String,
    pub kind: String,
    pub preview: Rc<String>,
    pub raw: Option<Rc<String>>,
    pub phase: Option<crate::checkpoint::Link>,
}

pub struct Doc {
    pub w: Wire,
    pub seq: usize,
    pub segment: Rc<Segment>,
    pub key: String,
    pub hidden: Option<Rc<String>>,
    pub old: Option<Previous>,
    pub current: Option<Rc<String>>,
    pub captured: bool,
    pub fresh: bool,
    pub protected: bool,
    pub count: usize,
    pub keep: Option<usize>,
    pub rate: f64,
}

impl Doc {
    pub fn text(&self) -> &str {
        &self.segment.text
    }
    pub fn raw(&self) -> &str {
        self.hidden
            .as_deref()
            .map(String::as_str)
            .unwrap_or_else(|| self.text())
    }
    pub fn old_kind(&self) -> &str {
        self.old.as_ref().map(|x| x.kind.as_str()).unwrap_or("")
    }
    pub fn old_saved(&self) -> usize {
        tokens(self.text()).saturating_sub(self.count)
    }
    pub fn reference(&self, kind: &str) -> String {
        format!("{kind}:{}", &self.key[1..])
    }
    pub fn base_ref(&self) -> String {
        self.old
            .as_ref()
            .map_or_else(|| self.reference("basis"), |p| p.name.clone())
    }
    pub fn new_key(thread: &str, id: &str, digest: &str) -> String {
        format!("g{}", &hash(format!("{thread}\n{id}\n{digest}"))[..20])
    }
}

pub struct Candidate {
    pub seq: usize,
    pub kind: &'static str,
    pub variant: &'static str,
    pub name: String,
    pub text: String,
    pub basis: Option<usize>,
}

impl Candidate {
    pub fn new(doc: &Doc, kind: &'static str, text: String) -> Self {
        Self {
            seq: doc.seq,
            kind,
            variant: "",
            name: doc.reference(kind),
            text,
            basis: None,
        }
    }

    pub fn delta(doc: &Doc, prior: &Doc, text: String, variant: &'static str) -> Self {
        let mut value = Self::new(doc, "delta", text);
        value.basis = if prior.old.is_some() {
            None
        } else {
            Some(prior.seq)
        };
        value.variant = variant;
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_and_dense_rows_are_bounded() {
        let valid = br#"{"type":"archive","thread":"abc","arguments":{"action":"help"}}"#;
        let q = serde_json::from_slice::<Request>(valid).unwrap();
        assert_eq!(q.arguments["action"], "help");
        let dense = format!("{{\"rows\":[{}{{}}]}}", "{},".repeat(16384));
        assert!(serde_json::from_slice::<Request>(dense.as_bytes()).is_err());
        let large = format!("{{\"options\":[{}0]}}", "0,".repeat(32768));
        assert!(serde_json::from_slice::<Request>(large.as_bytes()).is_err());
        let raw = format!("{{\"rows\":[{{\"text\":\"{}\"}}]}}", "灰".repeat(65536));
        assert_eq!(
            serde_json::from_slice::<Request>(raw.as_bytes())
                .unwrap()
                .rows[0]
                .text
                .as_ref()
                .unwrap()
                .len(),
            65536 * 3
        );
    }
}
