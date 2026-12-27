//! 仅使用上游订阅身份与官方 Responses 客户端。调用方只能选择内置合成题、模型和档位。
//! 整个入口没有任意提示词、工具、外部地址或对话历史参数。失败不重试，不切换 API 计费。
use crate::probe_tasks::{Exercise, REVISION};
use codex_api::{ApiError, Compression, ResponseEvent, ResponsesClient, TransportError, studio_signals};
use codex_core::config::ConfigBuilder;
use codex_login::default_client::ClientRedirectPolicy;
use codex_model_provider::{create_model_provider_from_local_config, resolve_request};
use codex_protocol::auth::AuthMode;
use codex_protocol::models::{ContentItem, MessagePhase, ResponseItem};
use futures::StreamExt;
use serde_json::{Value, json};
use std::io::Read;
use std::time::Duration;
use url::Url;

type Check<T> = Result<T, &'static str>;

fn supported(model: &str) -> bool {
    matches!(model,
        "gpt-6.3-astra" | "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.1-terra" |
        "gpt-6.1-sol" | "gpt-6-astra" | "gpt-6-sol" | "gpt-6-luna" | "gpt-5.6-luna")
}

fn first_party(raw: &str, path: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {return false;};
    url.scheme()=="https" && url.username().is_empty() && url.password().is_none()
        && url.port().is_none() && url.query().is_none() && url.fragment().is_none()
        && url.host_str().is_some_and(|h| h=="chatgpt.com" || h.ends_with(".chatgpt.com"))
        && url.path().trim_end_matches('/')==path
}

fn status_code(code:u16)->&'static str {
    match code {
        401 | 403 => "login",
        408 | 504 => "timeout",
        429 => "limit",
        400 | 404 | 422 => "unsupported",
        500..=599 => "server",
        _ => "transport",
    }
}
fn classify(error:ApiError) -> &'static str {
    match error {
        ApiError::Transport(TransportError::Http{status,..}) | ApiError::Api {status,..} => status_code(status.as_u16()),
        ApiError::Transport(TransportError::Timeout) => "timeout",
        ApiError::Transport(TransportError::Policy(_)) => "policy",
        ApiError::InvalidRequest { .. } | ApiError::ModelNotFound { .. } => "unsupported",
        ApiError::RateLimitExceeded { .. } | ApiError::RateLimit(_) => "limit",
        _ => "transport",
    }
}
async fn subscription() -> Check<ResponsesClient<codex_api::ReqwestTransport>> {
    let cfg=ConfigBuilder::default().without_project_context().build().await.map_err(|_| "config")?;
    let info=&cfg.model_provider;
    if cfg.model_provider_id!="openai" || !info.is_openai() || info.base_url.is_some()
        || info.env_key.is_some() || info.experimental_bearer_token.is_some() || info.auth.is_some()
        || info.gateway_oauth.is_some() || info.query_params.is_some()
        || !first_party(&cfg.chatgpt_base_url,"/backend-api")
    {
        return Err("subscription_only");
    }
    let provider=create_model_provider_from_local_config(info.clone(),&cfg).await.map_err(|_|"login")?;
    // 观测程序只使用当前可用的官方登录。需要刷新、外部凭证或工作身份时直接停止。
    #[cfg(test)]
    if provider.auth_manager().is_none_or(|m|m.needs_proactive_refresh()||m.has_external_auth()||m.is_workload_identity_selected()) {
        return Err("login_required");
    }
    let account=provider.auth().await.ok_or("login")?;
    if account.auth_mode()!=AuthMode::Chatgpt || account.is_fedramp_account() || !cfg.auth_config().allows_auth(&account) {
        return Err("subscription_only");
    }
    let routing=cfg.workspace_routing_context();
    let mut setup=resolve_request(provider.as_ref(), None, Some(&routing),cfg.http_client_factory()).await.map_err(|_|"routing")?;
    if !first_party(&setup.api_provider.base_url,"/backend-api/codex")
        || setup.api_provider.query_params.is_some()
        || !setup.auth.as_ref().is_some_and(|a|a.auth_mode()==AuthMode::Chatgpt && !a.is_fedramp_account())
    {
        return Err("subscription_only");
    }
    setup.redirect_policy=ClientRedirectPolicy::Reject;
    setup.api_provider.retry.max_attempts=0;
    setup.api_provider.retry.retry_5xx=false;
    setup.api_provider.retry.retry_429=false;
    setup.api_provider.retry.retry_transport=false;
    setup.api_provider.stream_idle_timeout=Duration::from_secs(65);
    let transport=setup.http_transport(codex_api::RESPONSES_PATH).map_err(|_|"transport")?;
    Ok(ResponsesClient::new(transport,setup.api_provider,setup.api_auth))
}

async fn perform(model: &str, effort: &str, seed:u32, ask:bool)->Check<Value> {
    let api=subscription().await?;
    if !ask {
        return Ok(json!({"ok":true,"subscription":true,"revision":REVISION,"sent":false}));
    }
    let q=Exercise::new(seed);
    let request=json!({
        "model":model,
        "instructions":"这是独立能力小测。只返回用户要求的整数数组；不调用工具，不读文件，不要求澄清。",
        "input":[{"type":"message","role":"user","content":[{"type":"input_text","text":q.text}]}],
        "store":false,"stream":true,"tools":[],"tool_choice":"none","parallel_tool_calls":false,
        "reasoning":{"effort":effort},"include":[]
    });
    let tracker=studio_signals::Tracker::default();
    tracker.begin(model,None);
    let mut stream=studio_signals::measure(Some(tracker.clone()),
        api.stream(request,Default::default(),Compression::None,None)).await.map_err(classify)?;
    let mut body=String::new();
    let mut from_delta=String::new();
    while let Some(item)=stream.next().await {
        match item.map_err(classify)? {
            ResponseEvent::OutputTextDelta(delta) if from_delta.len()<1024=>from_delta.push_str(&delta),
            ResponseEvent::OutputItemDone(ResponseItem::Message {role,content,phase,..})
                if role=="assistant" && phase!=Some(MessagePhase::Commentary)=>{
                    body.clear();
                    for part in content {
                        if let ContentItem::OutputText{text,..}=part
                            && body.len()<1024 {body.push_str(&text);}
                    }
                }
            ResponseEvent::Completed {token_usage,..}=>{
                let scored=q.score(if body.is_empty(){&from_delta}else{&body});
                let usage=token_usage.map(|n|json!({
                    "input":n.input_tokens, "cached":n.cached_input_tokens,"output":n.output_tokens,
                    "reasoning":n.reasoning_output_tokens,"total":n.total_tokens
                }));
                return Ok(json!({"ok":true,"sent":true,"revision":REVISION,"seed":seed,"model":model,"effort":effort,
                    "route":tracker.snapshot(),"grade":scored,"usage":usage}));
            }
            _=>{}
        }
    }
    Err("incomplete")
}

fn read() -> Check<Value> {
    let mut bytes=Vec::new();
    std::io::stdin().take(1025).read_to_end(&mut bytes).map_err(|_|"input")?;
    if bytes.len()>1024 {return Err("input");}
    let value:Value=serde_json::from_slice(&bytes).map_err(|_|"input")?;
    let args=value.as_object().ok_or("input")?;
    if args.keys().any(|k|!matches!(k.as_str(),"mode"|"model"|"seed"|"effort"|"consent")){return Err("input");}
    let mode=value["mode"].as_str().ok_or("input")?;
    let seed=value["seed"].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or("input")?;
    if mode=="exercise" {return Ok(Exercise::new(seed).offline());}
    if !matches!(mode,"check"|"run"){return Err("input");}
    let model=value["model"].as_str().ok_or("input")?;
    let effort=value["effort"].as_str().ok_or("input")?;
    if !supported(model)||!matches!(effort,"low"|"medium"|"high"){return Err("model");}
    if mode=="run"&&value["consent"]!="subscription-synthetic-v1"{return Err("consent");}
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_|"runtime")?;
    rt.block_on(async{
        tokio::time::timeout(Duration::from_secs(115),perform(model,effort,seed,mode=="run"))
            .await.map_err(|_|"timeout")?
    })
}
pub(crate) fn main(){
    let result=std::thread::Builder::new().name("studio-quality".into()).stack_size(16*1024*1024)
        .spawn(read).ok().and_then(|t|t.join().ok()).unwrap_or(Err("runtime"));
    let output=result.unwrap_or_else(|code|json!({"ok":false,"reason":code}));
    println!("{output}");
}

#[cfg(test)]
#[path = "cache_sample.rs"]
mod cache_sample;

#[cfg(test)]
#[path = "style_sample.rs"]
mod style_sample;
