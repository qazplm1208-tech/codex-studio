//! 合成表格、超长 JSON 和密集日志。所有位置与原始字节核对，不能将展示字段当作证据原文。
use super::*;

fn view(raw: &str, kind: &str) -> String {
    let limit = if kind == "ingress" { 3500 } else { 1550 };
    let value = excerpt(raw, limit, "891012abcdef", kind, "ingress:abcdefgh", true).unwrap();
    assert!(units(&value) <= limit);
    assert!(
        value.len() <= head(raw, limit * 42 / 100).len() + tail(raw, limit * 40 / 100).len() + 184
    );
    assert!(value.contains("[shadow:ingress:abcdefgh]"));
    assert!(value.contains("891012abcdef"));
    for line in value
        .lines()
        .filter(|s| s.starts_with("[L") && s.as_bytes().get(2).is_some_and(u8::is_ascii_digit))
    {
        let (label, piece) = line.split_once("] ").unwrap();
        let (line_no, col) = label[2..].split_once(":C").unwrap();
        let row = raw
            .lines()
            .nth(line_no.parse::<usize>().unwrap() - 1)
            .unwrap();
        let start = head(row, col.parse::<usize>().unwrap() - 1).len();
        assert!(
            row[start..].starts_with(piece),
            "摘录与原件坐标不一致：{label}"
        );
    }
    value
}
#[test]
fn rare_status_and_exact_measurements() {
    let records = (0..720)
        .map(|i| {
            let status = if i == 286 { "429 THROTTLED" } else { "200 OK" };
            let latency = if i == 133 { "-83.0071 ms" } else { "18.2 ms" };
            let count = if i == 411 {
                "磁盘配额异常 E_INS_739"
            } else {
                "received=904 bytes"
            };
            format!(
                "r{i:04} status={status} latency={latency} {count} {}",
                &hash(format!("k{i}"))[..28]
            )
        })
        .collect::<Vec<_>>();
    let raw = records.join("\r\n");
    for kind in ["ingress", "cut"] {
        let shown = view(&raw, kind);
        for i in [133, 286, 411] {
            assert!(
                shown.contains(&format!("[L{}:C1] {}", i + 1, records[i])),
                "漏掉表格记录 {i}"
            );
        }
        assert_eq!(view(&raw, kind), shown);
    }
    let clean = raw
        .replace("429 THROTTLED", "200 OK")
        .replace("-83.0071 ms", "18.2 ms")
        .replace("磁盘配额异常 E_INS_739", "received=904 bytes");
    let clean = view(&clean, "ingress");
    assert!(
        !clean.contains("429 THROTTLED")
            && !clean.contains("-83.0071 ms")
            && !clean.contains("配额异常")
    );
}

#[test]
fn isolated_variant_without_error_label() {
    let raw = (1..=631)
        .map(|i| {
            format!(
                "{i},calibrated,{},kg,4.50,mm",
                if i == 281 { "345.500" } else { "345.50" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let v = view(&raw, "cut");
    assert!(v.contains("[L281:C1] 281,calibrated,345.500,kg,4.50,mm"));
    assert!(!v.contains("诊断候选"));
}

#[test]
fn preserve_nested_complete_literals_and_duplicate_keys() {
    let point = r#"{"index":170,"id":9007199254740993,"id":9007199254740994,"raw":"\u951a\"点","nested":{"x":-83.007100,"y":2.3300E-07,"unit":"µm"},"point":[2.0000,-3.5000]}"#;
    let entries=(0..360).map(|i|if i==170{point.to_owned()}else{
        format!(r#"{{"index":{i},"id":90,"raw":"普通🧪","nested":{{"x":2.0,"y":3.0,"unit":"µm"}},"point":[8.01,9.001]}}"#)
    }).collect::<Vec<_>>();
    let pretty = format!(
        "{{\"source\":\"版本0.00\",\"measurements\":[{}],\"unit\":\"cm\"}}",
        entries.join(",")
    );
    for raw in [
        pretty,
        entries.join("\n"),
        format!("[{}]", entries.join(",")),
    ] {
        for kind in ["ingress", "cut"] {
            let got = view(&raw, kind);
            assert!(
                got.contains(point),
                "完整对象的重复键、长整数、Unicode 转义或坐标被改写"
            );
            assert!(!got.contains("9007199254740992"));
        }
    }
}

#[test]
fn huge_scalar_and_source_boundaries() {
    let original = format!(
        "{{\"left\":2.1100,\"skip\":\"{}\",\"right\":2.3300e+12,\"unit\":\"kg\"}}",
        "6.0234e+99".repeat(4000)
    );
    let got = view(&original, "ingress");
    for item in ["\"left\":2.1100", "\"right\":2.3300e+12", "\"unit\":\"kg\""] {
        assert!(got.contains(item))
    }
    assert!(!got.contains("6.023") && !got.contains("\"skip\":"));
    // 单个无法安全裁切的超宽数字，无完整值可取时保留原文。
    assert!(
        excerpt(
            &"9".repeat(68900),
            3500,
            "123456abcdef",
            "ingress",
            "ingress:abcdefgh",
            true
        )
        .is_none()
    );
    let around = format!(
        "{}\nError 302: 网络异常，保留证据\n{}",
        "🦊中文".repeat(7000),
        "測試🏯".repeat(5000)
    );
    assert!(view(&around, "cut").contains("[L2:C1] Error 302: 网络异常，保留证据"));
}

#[test]
fn one_non_numeric_record_in_table() {
    let odd = r#"{"x":null,"y":false,"unit":"N/A"}"#;
    let source = (0..650)
        .map(|i| {
            if i == 511 {
                odd.into()
            } else {
                format!(r#"{{"x":{i},"y":25.00,"unit":"m"}}"#)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(view(&source, "ingress").contains(&format!("[L512:C1] {odd}")));
}

#[test]
fn changed_record_uses_current_source_and_version() {
    let marker = "reading=-31.004500 ms xy=(-50.0010,87.12500) unit=µm";
    let newer = "reading=-31.004599 ms xy=(+39.2200,88.12500) unit=µm";
    let text = (0..1100)
        .map(|i| {
            if i == 430 {
                marker.to_owned()
            } else {
                format!("record={i} reading=17.0 ms xy=(33.21,12.12500) unit=µm")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let changed = text.replace(marker, newer);
    let ask = |raw: &str| {
        excerpt(
            raw,
            3500,
            &hash(raw)[..12],
            "ingress",
            "ingress:version",
            true,
        )
        .unwrap()
    };
    let first = ask(&text);
    let second = ask(&changed);
    assert!(first.contains(marker) && !first.contains(newer));
    assert!(second.contains(newer) && !second.contains(marker));
    assert!(first.contains(&hash(&text)[..12]) && second.contains(&hash(&changed)[..12]));
}

#[test]
fn no_scan_or_output_growth_on_pathological_nesting() {
    let raw = format!("{}{}{}", "[".repeat(70_000), "007", " ]".repeat(70_000));
    let got = excerpt(&raw, 1550, "abcdef012345", "cut", "cut:deep", true);
    if let Some(text) = got {
        assert!(units(&text) <= 1550)
    }
}
