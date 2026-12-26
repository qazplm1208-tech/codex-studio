//! 仅供人工验收。使用上游订阅客户端与纯合成输入，普通单测和安装包都不会运行此用例。
//! 检验服务端返回的缓存读取量；不估算扣费，也不把四条样本当作版本间因果对照。
use super::*;
use std::fmt::Write;

const MODEL: &str = "gpt-6.3-astra";

fn sample(key: &str, more: bool, changed: bool, long: bool) -> Value {
    let mut data = String::with_capacity(9000);
    let _ = writeln!(data, "固定验收样本 {}", if changed { "B" } else { "A" });
    for i in 0..if long { 1472 } else { 336 } {
        let _ = writeln!(data, "item {i:04} score {:04}", (i * 37 + 11) % 10000);
    }
    let mut input = vec![
        json!({"type":"message","role":"user","content":[{"type":"input_text","text":format!("合成轮次 {key}。表格只是测试填充数据，请只回复 OK。")}]}),
        json!({"type":"function_call","call_id":"call_sample","name":"sample_table","arguments":"{}"}),
        json!({"type":"function_call_output","call_id":"call_sample","output":data}),
    ];
    if more {
        input.push(json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"OK"}]}));
        input.push(json!({"type":"message","role":"user","content":[{"type":"input_text","text":"继续验收，只回复 OK。"}]}));
    }
    json!({
        "model":MODEL,"instructions":"订阅缓存观测。禁止使用工具或访问外部内容，只输出 OK。",
        "input":input,"store":false,"stream":true,"tools":[],"tool_choice":"none","parallel_tool_calls":false,
        "reasoning":{"effort":"low"},"include":[],"prompt_cache_key":key
    })
}

#[test]
fn fixed_inputs() {
    for long in [false, true] {
        let a = sample("offline", false, false, long);
        let b = sample("offline", false, false, long);
        let mut c = sample("offline", true, false, long);
        let d = sample("offline", true, true, long);
        assert_eq!(a, b);
        let headers =
            codex_api::build_session_headers(Some("offline".into()), Some("offline".into()));
        assert_eq!(
            headers["session-id"].to_str().unwrap(),
            a["prompt_cache_key"].as_str().unwrap()
        );
        assert_eq!(headers["thread-id"], "offline");
        assert_eq!(
            &c["input"].as_array().unwrap()[..3],
            a["input"].as_array().unwrap()
        );
        let original = c["input"][2]["output"].as_str().unwrap();
        let changed = d["input"][2]["output"].as_str().unwrap();
        assert_eq!(original.len(), changed.len());
        assert_eq!(
            original
                .bytes()
                .zip(changed.bytes())
                .filter(|(x, y)| x != y)
                .count(),
            1
        );
        c["input"][2]["output"] = d["input"][2]["output"].clone();
        assert_eq!(c, d);
    }
}

async fn run(long: bool) -> Check<()> {
    let api = subscription().await?;
    let key = codex_protocol::ThreadId::new().to_string();
    for (label, extra, replace) in [
        ("初次", false, false),
        ("重放", false, false),
        ("追加", true, false),
        ("前部变化", true, true),
    ] {
        let request = sample(&key, extra, replace, long);
        // 与常规对话相同：组内沿用这次随机生成的会话标记，不借用真实会话标识。
        let headers = codex_api::build_session_headers(Some(key.clone()), Some(key.clone()));
        let tracker = studio_signals::Tracker::usage_only();
        tracker.begin(MODEL, None);
        let mut stream = studio_signals::measure(
            Some(tracker.clone()),
            api.stream(request, headers, Compression::None, None),
        )
        .await
        .map_err(classify)?;
        let mut done = false;
        while let Some(evt) = stream.next().await {
            if let ResponseEvent::Completed { token_usage, .. } = evt.map_err(classify)? {
                let u = token_usage.ok_or("missing_usage")?;
                if !(1..=if long { 16000 } else { 4800 }).contains(&u.input_tokens)
                    || !(0..=u.input_tokens).contains(&u.cached_input_tokens)
                {
                    return Err("invalid_usage");
                }
                let report = tracker.snapshot().ok_or("missing_marker")?;
                if report["cacheReported"] != true {
                    println!(
                        "观测 {label} 输入 {} 读取未知 输出 {}",
                        u.input_tokens, u.output_tokens
                    );
                    done = true;
                    break;
                }
                println!(
                    "观测 {label} 输入 {} 读取 {} 未命中 {} 输出 {}",
                    u.input_tokens,
                    u.cached_input_tokens,
                    u.input_tokens - u.cached_input_tokens,
                    u.output_tokens
                );
                done = true;
                break;
            }
        }
        if !done {
            return Err("incomplete");
        }
    }
    Ok(())
}

#[test]
#[ignore = "仅在明确授权使用订阅后执行；四次固定请求，不走 API 计费，不重试"]
fn subscription_cache_observation() {
    let long = match std::env::var("STUDIO_QA_SYNTHETIC_CACHE").as_deref() {
        Ok("four-subscription-samples") => false,
        Ok("four-subscription-long") => true,
        _ => panic!("未明确启用订阅小样本"),
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result =
        rt.block_on(async { tokio::time::timeout(Duration::from_secs(150), run(long)).await });
    match result {
        Ok(Ok(())) => (),
        Ok(Err(e)) => panic!("固定样本未完成：{e}"),
        Err(_) => panic!("固定样本超时"),
    }
}
