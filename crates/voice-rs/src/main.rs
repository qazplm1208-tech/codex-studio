use codex_backend_client::Client;
use codex_http_client::{HttpClientFactory, OutboundProxyPolicy};
use codex_login::{AuthCredentialsStoreMode, AuthKeyringBackendKind, AuthManager, AuthRouteConfig};
use codex_model_provider::{ChatgptBaseUrl, auth_provider_from_auth};
use serde::Deserialize;
use serde_json::json;
use std::io::{self, BufRead, Read};
use std::path::PathBuf;
use std::time::Duration;
use url::Url;

// 每个进程只处理一段语音。父进程通过匿名管道发送控制头和音频，拒绝接收认证字段。
const MAX_WAV: usize = 44 + 16000 * 2 * 180;
const MAX_MESSAGE: usize = 64 * 1024;
const API_TRANSCRIBE: &str = "https://api.openai.com/v1/audio/transcriptions";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    mode: String,
    #[serde(default)]
    store: AuthCredentialsStoreMode,
    #[serde(default)]
    endpoint: Option<String>,
    #[serde(default)]
    workspace: Option<String>,
}

type Result<T> = std::result::Result<T, &'static str>;

fn validate_wav(bytes: &[u8]) -> Result<()> {
    if bytes.len() < 6444 || bytes.len() > MAX_WAV
        || &bytes[..4] != b"RIFF" || &bytes[8..16] != b"WAVEfmt "
        || &bytes[16..24] != b"\x10\0\0\0\x01\0\x01\0"
        || bytes[24..28] != 16000u32.to_le_bytes()
        || bytes[28..32] != 32000u32.to_le_bytes()
        || &bytes[32..40] != b"\x02\0\x10\0data"
        || bytes[4..8] != ((bytes.len()-8) as u32).to_le_bytes()
        || bytes[40..44] != ((bytes.len()-44) as u32).to_le_bytes()
        || bytes.len() % 2 != 0 {
        return Err("录音格式不正确或时长超出限制。");
    }
    Ok(())
}

fn read_input() -> Result<(Request, Vec<u8>)> {
    let mut input = io::stdin().lock();
    let mut header = String::new();
    input.by_ref().take(4097).read_line(&mut header).map_err(|_| "读取听写参数失败。")?;
    if header.len()>4096 || !header.ends_with('\n') {return Err("听写参数过长或不完整。")}
    let req: Request=serde_json::from_str(&header).map_err(|_|"无法解析听写参数。")?;
    let mut bytes = Vec::new();
    input.take((MAX_WAV + 1) as u64).read_to_end(&mut bytes).map_err(|_|"录音读取失败。")?;
    validate_wav(&bytes)?;
    Ok((req,bytes))
}

// 交由 Codex 的登录管理器处理认证。应用不会自行解析登录文件、打印认证值或将其传给渲染进程。
async fn manager(req: &Request) -> Result<AuthManager> {
    let home=std::env::var_os("CODEX_HOME").map(PathBuf::from).filter(|p|p.is_absolute()&&p.is_dir())
        .ok_or("未找到 Codex 数据目录。")?;
    let factory=HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault);
    let auth=AuthManager::new(home,req.mode=="openai",req.store,None,None,
          AuthKeyringBackendKind::default(),AuthRouteConfig::from_http_client_factory(factory)).await;
    Ok(auth)
}

async fn chatgpt(req:&Request,wav:&[u8])->Result<String>{
    if req.endpoint.is_some(){return Err("账号听写只支持 Codex 官方服务。")}
    let auth_manager=manager(req).await?;
    let auth=auth_manager.auth_cached().filter(|a|a.is_chatgpt_auth())
        .ok_or("未找到可用的 ChatGPT 登录状态，请在原版界面确认账号后重试。")?;
    if req.workspace.is_some() && auth.get_account_id() != req.workspace {return Err("工作区已切换，请重新听写。");}
    let endpoint=ChatgptBaseUrl::default();
    let client=Client::from_auth_with_runtime_without_redirects(
        endpoint.resolve(&auth), &auth, auth_manager.http_client_factory(),None,&Default::default()
    ).await.map_err(|_|"无法初始化 Codex 的官方听写客户端。")?;
    // 保留官方单段录音转写的格式、目标校验和响应限制。
    client.transcribe_audio("audio/wav",wav).await.map_err(|e|{
        if e.to_string()=="transcription failed" {
            "Codex 听写服务未接受这段录音，请确认账号及听写可用性。"
        } else {
            "未能完成 Codex 听写，请检查网络及账号状态。"
        }
    })
}

// 兼容网关与官方账号隔离。仅向配置的网关发音频，不把 ChatGPT 或 OpenAI 的认证信息带到网关。
fn gateway_endpoint(s:&str)->Result<Url>{
    let mut url=Url::parse(s).map_err(|_|"API 服务地址不正确。")?;
    if !url.username().is_empty()||url.password().is_some()||url.query().is_some()||url.fragment().is_some()
       || !url.has_host() || (url.scheme()!="https" &&
         !(url.scheme()=="http" && matches!(url.host_str(),Some("localhost"|"127.0.0.1"|"[::1]")))){
        return Err("自定义听写服务只允许 HTTPS 或本机地址，不支持带凭据的地址。")
    }
    let prefix=url.path().trim_end_matches('/').to_owned();
    url.set_path(&format!("{prefix}/audio/transcriptions"));
    Ok(url)
}

async fn api(req:&Request,wav:Vec<u8>)->Result<String>{
    let http=reqwest::Client::builder().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(60)).user_agent("Codex-Studio/0.177.4")
        .build().map_err(|_|"无法建立音频转写连接。")?;
    let request=match req.mode.as_str(){
        "openai" if req.endpoint.is_none()=>{
            let auth_manager=manager(req).await?;
            let auth=auth_manager.auth_cached().filter(|a|a.is_api_key_auth())
                .ok_or("当前 Codex 配置没有可用的 OpenAI API 登录。")?;
            let provider=auth_provider_from_auth(&auth);
            let headers=provider.apply_auth_headers(Default::default()).await.map_err(|_|"OpenAI API 认证失败。")?;
            http.post(API_TRANSCRIBE).headers(headers)
        }
        "gateway"=>{
            let base=req.endpoint.as_deref().ok_or("尚未设置兼容的转写服务。")?;
            http.post(gateway_endpoint(base)?)
        }
        _=>return Err("当前账号模式不支持该听写服务。"),
    };
    let file=reqwest::multipart::Part::bytes(wav).file_name("audio.wav")
        .mime_str("audio/wav").map_err(|_|"无法构造录音文件。")?;
    let form=reqwest::multipart::Form::new().text("model","gpt-4o-mini-transcribe").part("file",file);
    let mut response=request.multipart(form).send().await.map_err(|_|"听写 API 连接失败，请检查网络。")?;
    match response.status().as_u16(){
        200..=299=>{},
        401|403=>return Err("听写 API 未授权。请检查该供应商的转写服务或代理鉴权。"),
        404|405|501=>return Err("当前供应商没有提供兼容的音频转写接口。"),
        429=>return Err("转写服务达到用量或频率限制，请稍后重试。"),
        300..=399=>return Err("转写服务返回重定向，已停止发送录音。"),
        _=>return Err("转写服务未接受该请求，请确认模型与音频接口可用。")
    }
    let mut data=Vec::new();
    while let Some(chunk)=response.chunk().await.map_err(|_|"未收到完整的听写结果。")?{
        if data.len()+chunk.len()>MAX_MESSAGE{return Err("听写结果过长。")}
        data.extend_from_slice(&chunk);
    }
    let value:serde_json::Value=serde_json::from_slice(&data).map_err(|_|"转写服务响应不是有效的 JSON。")?;
    value["text"].as_str().map(str::to_owned).ok_or("转写响应没有文字字段。")
}

async fn run()->Result<String>{
    let (req,wav)=read_input()?;
    let text=match req.mode.as_str(){
        "chatgpt"=>chatgpt(&req,&wav).await?,
        "openai"|"gateway"=>api(&req,wav).await?,
        _=>return Err("不支持的听写来源。")
    };
    if text.trim().is_empty(){return Err("没有识别到语音，请重新听写。")}
    Ok(text.trim().to_string())
}

#[tokio::main(flavor="current_thread")]
async fn main(){
    // 后端错误可能包含私密语音或账号信息，输出只包含结果或固定的中文提示。
    std::panic::set_hook(Box::new(|_|{}));
    codex_utils_rustls_provider::ensure_rustls_crypto_provider();
    let result=tokio::time::timeout(Duration::from_secs(65),run()).await
        .unwrap_or(Err("听写请求超时，请稍后重试。"));
    match result{
        Ok(text)=>println!("{}",json!({"ok":true,"text":text})),
        Err(e)=>{println!("{}",json!({"ok":false,"error":e}));std::process::exit(1)}
    }
}
