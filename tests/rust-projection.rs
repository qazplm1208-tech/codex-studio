// 在全新的隔离目录中包含 studio_diagnostics.rs 的计量代码；只用合成输入。
// 在 MSVC 开发环境运行 node tests/rust-projection-check.cjs。此脚本不会连接模型。
pub fn bench() {
    use std::hint::black_box;
    use std::time::Instant;
    let mut rows: Vec<ResponseItem> = Vec::new();
    for i in 0..400 {
        let text = format!("分段 {i}：文本 包含换行\n\t\"转义\" 与 Unicode 🐟。").repeat(58);
        let call = format!("call_{i}");
        for value in [
            json!({"type":"message","role":"user","content":[{"type":"input_text","text":text}]}),
            json!({"type":"function_call","call_id":call,"name":"read_file","arguments":format!("{{\"n\":{i}}}")}),
            json!({"type":"function_call_output","call_id":call,"output":[{"type":"input_text","text":text}]}),
            json!({"type":"custom_tool_call","call_id":call,"name":"exec","input":text}),
            json!({"type":"custom_tool_call_output","call_id":call,"output":text}),
            json!({"type":"reasoning","summary":[],"encrypted_content":text}),
        ] {
            rows.push(serde_json::from_value(value).expect("合成项必须可解码"));
        }
    }
    let previous: Vec<_> = rows
        .iter()
        .map(|item| request_mark(item, "data", None).unwrap())
        .collect();
    let mut bytes = 0;
    for (i, (item, prior)) in rows.iter().zip(&previous).enumerate() {
        let old = mark(item, "data").unwrap();
        let fresh = request_mark(item, "data", Some(prior)).unwrap();
        assert_eq!((old.value, old.bytes), (fresh.value, fresh.bytes));
        let changed = &rows[(i + 6) % rows.len()];
        let other = request_mark(changed, "data", Some(prior)).unwrap();
        assert_ne!(old.value, other.value);
        assert_eq!(other.value, mark(changed, "data").unwrap().value);
        bytes += old.bytes;
    }
    let mut old_times = Vec::new();
    let mut new_times = Vec::new();
    let old = || {
        let now = Instant::now();
        for item in &rows {
            black_box(mark(black_box(item), "history").unwrap());
        }
        for item in &rows {
            black_box(mark(black_box(item), "data").unwrap());
        }
        now.elapsed().as_micros()
    };
    let new = || {
        let now = Instant::now();
        for item in &rows {
            black_box(item_stamp(black_box(item)).unwrap());
        }
        for (item, prior) in rows.iter().zip(&previous) {
            black_box(request_mark(black_box(item), "data", Some(prior)).unwrap());
        }
        now.elapsed().as_micros()
    };
    for i in 0..24 {
        if i % 2 == 0 {
            old_times.push(old());
            new_times.push(new());
        } else {
            new_times.push(new());
            old_times.push(old());
        }
    }
    old_times.sort_unstable();
    new_times.sort_unstable();
    println!(
        "{{\"条目\":{},\"字节\":{},\"轮数\":24,\"旧中位微秒\":{},\"新中位微秒\":{},\"旧P95微秒\":{},\"新P95微秒\":{}}}",
        rows.len(),
        bytes,
        old_times[11],
        new_times[11],
        old_times[22],
        new_times[22]
    );
}
