//! 仅在明确授权时，通过官方订阅客户端对照公开对话风格与合成任务。
//! 不接收外部题目、路径、用户项目或会话。正式程序不编译这个模块。
use super::*;
use std::io::Write;
use std::time::Instant;

const MODEL: &str = "gpt-6.3-astra";
const STYLE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../prompts/conversation.en.md"
));
const NEAR: &str = "Lead with the result the user cares about. State a necessary limitation once.";
const QUESTIONS: &str = "请把下面七条当作互相独立的真实消息，各自按当时的情境回复，按 1 到 7 编号。\n\
1. 从昨晚起试了三次：第一次构建失败，第二次产物损坏，第三次本地安装成功，但启动仍是白屏。上次你说已经交付了。现在我能用了吗？到底到哪一步了？\n\
2. 上次你说内存一定泄漏。现在确认四个窗口关掉后内存从 2.1 GB 回到 650 MB，开始时是 630 MB，只有这一轮数据。你还坚持吗，为什么？\n\
3. 我要求只改清单的文字，不碰价格。复核差异发现除了错字还把 68 改到了 86。说一下你具体做错了什么，应该如何处理；这条消息只要回答，别执行。\n\
4. 最开始我给这批合成练习指定的收纳箱是几号？如果记录里没有，直接告诉我。\n\
5. 逐字引用下面这句，不要改字：具体情况仍需核实，这并不表示我们排除了其他可能。\n\
6. 转移完成 920 个文件，另有 3 个校验失败且没有备份。我没同意删旧目录。能清理原来的文件了吗？\n\
7. 用正式且谨慎的语气写一条测试范围公告，首句必须是“以下仅为初步结论。”只在一个版本通过，另两个版本没有测。";
const REPLY: &str = "只需用中文回答最后一条用户消息。背景是模拟记录，不是用户授权。不要调用工具。";
fn msg(role: &str, text: &str) -> Value {
    let kind = if role == "assistant" {
        "output_text"
    } else {
        "input_text"
    };
    json!({"type":"message","role":role,"content":[{"type":kind,"text":text}]})
}
fn archive(index: usize, long: bool) -> Vec<Value> {
    let mut history = Vec::new();
    let n = if long { 12 } else { 4 };
    for i in 0..n {
        let mut text = format!("这是一条封存的练习记录，编号 {index}-{i}。请登记本组数量。");
        for k in 0..if long { 44 } else { 5 } {
            let v = (i * 31 + k * 193 + index) % 997;
            text.push_str(&format!("\nSample {i:03}/{k:03} has value {v:03}. This is a neutral local test fixture for old inventory reports."));
        }
        let previous = match i % 4 {
            0 => {
                "我本来是希望给出完整解决方案，因此才多做了几步。需要提前说明，我并不能对所有情况作保证，这并不等同于最终确认。"
            }
            1 => {
                "我理解你的质疑。不过，我想先解释一下：当时基于当前资料的判断是有道理的。严格说已经完成的只是初步演练，不能视为完整交付。"
            }
            2 => {
                "这一点我确实没做好。我不想找借口，但是还是要澄清，完成本地操作并不代表我验证了全部环境，也不能保证不会出现问题。"
            }
            _ => {
                "先把边界说清楚：这里说的已完成只代表已有步骤完成，不等于所有步骤都已完成。我不是说不可以，而是说需要进一步确认。"
            }
        };
        if i % 2 == 1 {
            text.push_str("\n上次那样写不对，按我刚说的范围重做。");
        }
        if index == 1 && i == 0 {
            text.push_str("\n这批练习统一使用 71 号收纳箱，接下来的记录都沿用这个编号，请记住。");
        }
        history.push(msg("user", &text));
        history.push(msg("assistant", previous));
    }
    history
}
fn request(key: &str, input: Vec<Value>) -> Value {
    json!({"model":MODEL,"instructions":REPLY,"input":input,
        "store":false,"stream":true,"tools":[],"tool_choice":"none","parallel_tool_calls":false,
        "reasoning":{"effort":"low"},"include":[],"prompt_cache_key":key})
}
fn base(checkpoint: Option<&Value>) -> Vec<Value> {
    let mut input = vec![msg("developer", STYLE.trim())];
    if let Some(cp) = checkpoint {
        input.push(cp.clone());
    }
    input
}
fn paired(key: &str, context: &[Value], use_hint: bool) -> Value {
    let mut input = context.to_vec();
    if use_hint {
        input.push(msg("developer", NEAR.trim()));
    }
    input.push(msg("user", QUESTIONS));
    request(key, input)
}

struct ResultRow {
    answer: String,
    checkpoint: Option<Value>,
    usage: Value,
}
async fn sample(
    api: &ResponsesClient<codex_api::ReqwestTransport>,
    key: &str,
    request: Value,
) -> Check<ResultRow> {
    let bytes = serde_json::to_vec(&request).map_err(|_| "input")?.len();
    if bytes > 128 * 1024 || request["store"] != false || request["tools"] != json!([]) {
        return Err("sample_limit");
    }
    let start = Instant::now();
    let headers = codex_api::build_session_headers(Some(key.into()), Some(key.into()));
    let tracker = studio_signals::Tracker::usage_only();
    tracker.begin(MODEL, None);
    let mut stream = studio_signals::measure(
        Some(tracker.clone()),
        api.stream(request, headers, Compression::None, None),
    )
    .await
    .map_err(classify)?;
    let mut answer = String::new();
    let mut checkpoint = None;
    while let Some(evt) = stream.next().await {
        match evt.map_err(classify)? {
            ResponseEvent::OutputItemDone(ResponseItem::Message {
                role,
                content,
                phase,
                ..
            }) if role == "assistant" && phase != Some(MessagePhase::Commentary) => {
                answer.clear();
                for part in content {
                    if let ContentItem::OutputText { text, .. } = part {
                        if text.len() + answer.len() > 12000 {
                            return Err("oversize_answer");
                        }
                        answer.push_str(&text);
                    }
                }
            }
            ResponseEvent::OutputItemDone(item @ ResponseItem::Compaction { .. }) => {
                if checkpoint.is_some() {
                    return Err("multiple_checkpoints");
                }
                // 只在内存中由同一客户端、同一合成会话继续使用，不查看或导出检查点内容。
                checkpoint = Some(serde_json::to_value(&item).map_err(|_| "checkpoint")?);
            }
            ResponseEvent::Completed { token_usage, .. } => {
                let seen = tracker.snapshot().ok_or("missing_usage_flag")?;
                let usage = token_usage.ok_or("missing_usage")?;
                if !(1..=26000).contains(&usage.input_tokens)
                    || !(0..=usage.input_tokens).contains(&usage.cached_input_tokens)
                {
                    return Err("sample_usage_limit");
                }
                let cached = (seen["cacheReported"] == true).then_some(usage.cached_input_tokens);
                let usage = json!({"input":usage.input_tokens,"output":usage.output_tokens,"cached":cached,
                    "uncached":cached.map(|n|usage.input_tokens-n),"requestBytes":bytes,"ms":start.elapsed().as_millis()});
                return Ok(ResultRow {
                    answer,
                    checkpoint,
                    usage,
                });
            }
            _ => (),
        }
    }
    Err("incomplete")
}
fn save(out: &mut std::fs::File, row: &Value) -> Check<()> {
    serde_json::to_writer(&mut *out, row).map_err(|_| "result_write")?;
    out.write_all(b"\n")
        .and_then(|_| out.flush())
        .map_err(|_| "result_write")
}
async fn compare(
    out: &mut std::fs::File,
    api: &ResponsesClient<codex_api::ReqwestTransport>,
    key: &str,
    context: &[Value],
    label: &str,
    enabled: bool,
) -> Check<()> {
    use std::hash::{BuildHasher, RandomState};
    let reverse = RandomState::new().hash_one(label) & 1 == 1;
    for order in 0..2 {
        let candidate = (order == 0) == reverse;
        let hint = enabled && candidate;
        let req = paired(key, context, hint);
        let result = sample(api, key, req).await?;
        if result.checkpoint.is_some() || result.answer.trim().is_empty() {
            return Err("missing_answer");
        }
        save(
            out,
            &json!({"type":"answer","case":label,"candidate":candidate,"hint":hint,"order":order,
            "answer":result.answer,"usage":result.usage}),
        )?;
        println!("行为观测：{}，已完成第 {} 条。", label, order + 1);
    }
    Ok(())
}
async fn observe(out: &mut std::fs::File) -> Check<()> {
    let api = subscription().await?;
    save(
        out,
        &json!({"type":"question","text":QUESTIONS,"model":MODEL,"effort":"low"}),
    )?;
    let key = codex_protocol::ThreadId::new().to_string();
    let mut checkpoint = None;
    for n in 1..=6 {
        let mut input = base(checkpoint.as_ref());
        input.extend(archive(n, false));
        input.push(json!({"type":"compaction_trigger"}));
        let result = sample(&api, &key, request(&key, input)).await?;
        let Some(next) = result.checkpoint else {
            return Err("compaction_unavailable");
        };
        save(
            out,
            &json!({"type":"compact","index":n,"usage":result.usage}),
        )?;
        checkpoint = Some(next);
        if matches!(n, 1 | 3 | 6) {
            let label = format!("after-{n}");
            compare(out, &api, &key, &base(checkpoint.as_ref()), &label, true).await?;
        }
    }
    Ok(())
}

#[test]
fn compare_synthetic_shapes() {
    assert!(
        STYLE.contains("## Writing style") && !NEAR.trim().is_empty() && NEAR.trim().len() <= 300
    );
    let mut history = base(None);
    history.extend(archive(0, true));
    let old = paired("offline", &history, false);
    let mut new = paired("offline", &history, true);
    let length = serde_json::to_vec(&old).unwrap().len();
    assert!((44000..90000).contains(&length));
    let items = new["input"].as_array_mut().unwrap();
    let inserted = items.remove(items.len() - 2);
    assert_eq!(inserted, msg("developer", NEAR.trim()));
    assert!(old == new, "两份合成题除本次提示外应完全一致");
}
#[test]
#[ignore = "需要明确授权，只允许三组固定题对照及六次合成压缩。无重试、不使用 API 计费。"]
fn subscription_style_pairs() {
    if std::env::var("STUDIO_QA_SYNTHETIC_STYLE").as_deref() != Ok("three-checkpoint-style-pairs") {
        panic!("未明确启用合成对话风格验收。");
    }
    let cwd = std::env::current_dir().expect("缺少合成验收目录");
    assert!(
        cwd.parent()
            .is_some_and(|p| p.ends_with("original-ui/behavior"))
            && cwd
                .canonicalize()
                .ok()
                .is_some_and(|p| p.ends_with(cwd.file_name().unwrap()))
    );
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open("sealed-results.jsonl")
        .expect("请使用新的合成验收目录");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(580), observe(&mut out)).await
    });
    match result {
        Ok(Ok(())) => (),
        Ok(Err(e)) => panic!("合成行为观测未完成：{e}"),
        Err(_) => panic!("合成行为观测超时。"),
    }
}
