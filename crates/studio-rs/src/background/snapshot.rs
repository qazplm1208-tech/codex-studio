//! 上次送给模型的快照只留在当前进程。差量始终可用指定的基线还原，断线或跨页只返回全量。
use crate::{Res, V, digest, json, string};

pub(super) fn revision(v: &V) -> String {
    digest(v.to_string())[..24].to_owned()
}
pub(super) fn control<'a>(v: &'a V, id: &str) -> Res<&'a V> {
    v["controls"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["id"] == id)
        .ok_or_else(|| "当前可见范围中没有这个控件，请重新读取。".into())
}
fn lines_delta(old: &[V], new: &[V]) -> V {
    let prefix = old.iter().zip(new).take_while(|(x, y)| x == y).count();
    let tail = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    json!({"start":prefix,"delete":old.len()-prefix-tail,"insert":&new[prefix..new.len()-tail]})
}
fn delta(a: &V, b: &V) -> V {
    let mut changes = json!({});
    for (k, x) in b.as_object().into_iter().flatten() {
        if x == &a[k] {
            continue;
        }
        match k.as_str() {
            "lines" => {
                changes["splice"] = lines_delta(
                    a[k].as_array().map_or(&[][..], Vec::as_slice),
                    x.as_array().map_or(&[][..], Vec::as_slice),
                )
            }
            "controls" => {
                let ids = |doc: &V| -> Vec<V> {
                    doc["controls"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|x| x["id"].clone())
                        .collect()
                };
                let before = ids(a);
                let after = ids(b);
                let removed: Vec<_> = before.iter().filter(|id| !after.contains(id)).collect();
                let modified: Vec<_> = x
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|v| control(a, string(&v["id"])).ok() != Some(*v))
                    .collect();
                if !removed.is_empty() {
                    changes["removed"] = json!(removed)
                }
                if !modified.is_empty() {
                    changes["controls"] = json!(modified)
                }
                if before != after {
                    changes["order"] = json!(after)
                }
            }
            _ => changes[k] = x.clone(),
        }
    }
    changes
}

#[derive(Default)]
pub(super) struct Last {
    pub state: V,
    pub revision: String,
}
impl Last {
    pub fn report(&mut self, mut next: V, known: &str, delta_allowed: bool) -> V {
        let next_rev = revision(&next);
        let valid = delta_allowed
            && !known.is_empty()
            && known == self.revision
            && self.state["doc"] == next["doc"];
        if valid && self.state == next {
            return json!({"revision":next_rev,"unchanged":true});
        }
        let compact = if valid {
            let d = json!({"base":known,"revision":next_rev,"changes":delta(&self.state,&next)});
            (d.to_string().len() < next.to_string().len()).then_some(d)
        } else {
            None
        };
        self.revision = next_rev;
        self.state = next.clone();
        if let Some(d) = compact {
            return d;
        }
        next["revision"] = json!(self.revision);
        next["full"] = json!(true);
        next
    }
    pub fn target(&self, id: &str, action: &str, value: Option<&str>, fresh: &V) -> Res<V> {
        if !fresh["doc"].is_string() || self.state["doc"] != fresh["doc"] {
            return Err("目标文档或授权已变化，未继续执行。".into());
        }
        let mut data = json!({"action":action,"doc":fresh["doc"],"value":value});
        if !id.is_empty() {
            let before = control(&self.state, id)?;
            let now = control(fresh, id)?;
            if before["disabled"] == true
                || now["disabled"] == true
                || [
                    "role",
                    "label",
                    "destination",
                    "linkVersion",
                    "version",
                    "options",
                ]
                .iter()
                .any(|&k| before[k] != now[k])
            {
                return Err("目标已变化或不可用，未继续执行。".into());
            }
            for k in [
                "id",
                "role",
                "label",
                "destination",
                "linkVersion",
                "version",
            ] {
                data[k] = now[k].clone()
            }
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changes_roundtrip() {
        let a = json!({"doc":"d","lines":["开头","旧行","风景"],"controls":[{"id":"1","label":"旧"},{"id":"2","label":"常驻"}]});
        let b = json!({"doc":"d","lines":["开头","新行","字幕","风景"],"controls":[{"id":"2","label":"常驻"},{"id":"3","label":"新"}]});
        let d = delta(&a, &b);
        assert_eq!(
            d["splice"],
            json!({"start":1,"delete":1,"insert":["新行","字幕"]})
        );
        assert_eq!(d["removed"], json!(["1"]));
        assert_eq!(d["order"], json!(["2", "3"]));
        assert_eq!(d["controls"], json!([{"id":"3","label":"新"}]));
        let mut m = Last::default();
        let x = m.report(a.clone(), "", true);
        let r = string(&x["revision"]);
        assert_eq!(m.report(a.clone(), r, true)["unchanged"], true);
        assert_eq!(m.report(a.clone(), "bad", true)["full"], true);
        assert_eq!(m.report(a.clone(), r, false)["full"], true);
        assert!(m.target("1", "click", None, &b).is_err());
        let mut c = a.clone();
        c["doc"] = json!("e");
        assert_eq!(m.report(c, r, true)["full"], true);
    }
}
