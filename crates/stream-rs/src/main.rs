use base64::{Engine, engine::general_purpose::STANDARD};
use codex_http_client::{HttpClientFactory, OutboundProxyPolicy};
use codex_login::{AuthCredentialsStoreMode, AuthKeyringBackendKind, AuthManager, AuthRouteConfig};
use codex_model_provider::{ChatgptBaseUrl, auth_provider_from_auth_manager};
use codex_websocket_client::{WebSocketConnector, WebSocketConnection};
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout};
use tokio_tungstenite::tungstenite::{
    Error as WebSocketError, Message, client::IntoClientRequest, protocol::WebSocketConfig
};
use url::Url;
use uuid::Uuid;

type Result<T> = std::result::Result<T, &'static str>;
const RATE:usize=16000;
const MAX_FRAME:usize=8192;
const LIMIT:usize=RATE*2*180;
const CONNECTION_ERROR:&str="未能连接 Codex 流式听写。请检查网络，或在设置中切换至整段转写。";
const INTERRUPTED:&str="流式听写连接中断。请检查网络后重试。";

// 只接受来自父进程的登录存储类型和当前工作区标识。禁止外部指定网址或身份凭据。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    #[serde(default)]
    store:AuthCredentialsStoreMode,
    workspace:Option<String>,
}

fn emit(kind:&str,text:&str)->Result<()>{
    let mut out=io::stdout().lock();
    writeln!(out,"{}",json!({"type":kind,"text":text})).and_then(|_|out.flush())
        .map_err(|_|"听写窗口已关闭。")
}

#[derive(Default,Debug)]
struct Part {
    id:String,
    revision:Option<u64>,
    text:String,
    final_text:bool,
}
#[derive(Default)]
struct Transcript {parts:Vec<Part>}
impl Transcript {
    fn apply(&mut self,e:&Value)->bool{
        let Some(id)=e.get("utterance_id").and_then(Value::as_str) else{return false};
        let kind=e["type"].as_str().unwrap_or("");
        let part=match self.parts.iter_mut().find(|p|p.id==id){
            Some(p)=>p,
            None=>{
                self.parts.push(Part{id:id.to_owned(),..Default::default()});
                self.parts.last_mut().unwrap()
            }
        };
        if !matches!(kind,"transcript.segment"|"transcript.final"|"transcript.delta"){return false}
        let (Some(revision),Some(text))=(e["revision"].as_u64(),e["text"].as_str()) else{return false};
        let is_final=kind=="transcript.final";
        // 同一语段按版本替换，定稿优先，迟到的预览不能覆盖定稿。
        if part.final_text&&!is_final{return false}
        if (part.final_text||!is_final)&&part.revision.is_some_and(|r|revision<r){return false}
        if kind=="transcript.delta"{
            if part.revision==Some(revision){return false}
            part.text.push_str(text);
        }else{
            part.text=text.to_owned();
        }
        part.revision=Some(revision);
        part.final_text=is_final;
        true
    }
    fn render(&self)->String{
        let mut result=String::new();
        for part in &self.parts{
            let piece=part.text.trim();
            if piece.is_empty(){continue}
            if result.ends_with(|c:char|c.is_ascii_alphanumeric()||matches!(c,'.'|'!'|'?'|','|';'|':')) &&
               piece.starts_with(|c:char|c.is_ascii_alphanumeric()){
                result.push(' ');
            }
            result.push_str(piece)
        }
        result
    }
    fn pending(&self)->bool{
        self.parts.iter().any(|p|!p.final_text&&!p.text.trim().is_empty())
    }
}

// 身份校验和 TLS/代理由固定版本的 Codex 客户端库完成。整个会话只使用官方地址。
async fn connect(h:Header)->Result<WebSocketConnection>{
    let home=std::env::var_os("CODEX_HOME").map(std::path::PathBuf::from)
        .filter(|p|p.is_absolute()&&p.is_dir()).ok_or("找不到当前 Codex 目录。")?;
    let factory=HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault);
    let manager=Arc::new(AuthManager::new(home,false,h.store,None,None,AuthKeyringBackendKind::default(),
                  AuthRouteConfig::from_http_client_factory(factory)).await);
    let auth=manager.auth_cached().filter(|a|a.is_chatgpt_auth()).ok_or("请先登录 ChatGPT 后再使用流式听写。")?;
    if h.workspace.is_some()&&auth.get_account_id()!=h.workspace{return Err("工作区已切换，请重新听写。")}
    let mut url=Url::parse(ChatgptBaseUrl::default().resolve(&auth)).map_err(|_|CONNECTION_ERROR)?;
    if url.origin().ascii_serialization()!="https://chatgpt.com"{return Err("当前工作区的后端不适用于流式听写。")}
    url.set_scheme("wss").map_err(|_|CONNECTION_ERROR)?;
    url.set_path("/backend-api/dictation/stream");
    url.set_query(Some("dictation_surface=composer&client_type=desktop"));
    let mut request=url.as_str().into_client_request().map_err(|_|CONNECTION_ERROR)?;
    let headers=request.headers_mut();
    headers.insert("sec-websocket-protocol","chatgpt-dictation, codex-desktop".parse().unwrap());
    headers.insert("user-agent","Codex-Studio/0.177.4".parse().unwrap());
    headers.insert("accept-language","zh-CN".parse().unwrap());
    let provider=auth_provider_from_auth_manager(Arc::clone(&manager),&auth);
    *headers=provider.apply_auth_headers(std::mem::take(headers)).await.map_err(|_|"Codex 登录状态不可用，请重新检查登录。")?;
    let conn=WebSocketConnector::new(&manager.http_client_factory()).map_err(|_|"无法初始化 Codex 安全连接。")?.with_tcp_nodelay();
    let mut config=WebSocketConfig::default();
    config.max_message_size=Some(1024*1024);config.max_frame_size=Some(1024*1024);
    let (socket,_)=conn.connect(request,config).await.map_err(|e|match e{
        WebSocketError::Http(ref r)=> match r.status().as_u16(){
           401|403=>"此账号或工作区未获准使用 Codex 流式听写。可在设置中选择整段转写。",
           429=>"流式听写遇到用量或频率限制，请稍后再试。",
           404=>"当前 Codex 服务未提供流式听写。",
           _=>CONNECTION_ERROR
        },
        WebSocketError::Tls(_)=>"流式听写安全连接失败，请检查系统证书。",
        WebSocketError::Protocol(_)=>"Codex 流式听写握手未能完成。",
        _=>CONNECTION_ERROR
    })?;
    Ok(socket)
}
fn start_packet()->Value{
    json!({
        "type":"session.start",
        "dictation_session_id":Uuid::new_v4().to_string(),
        "attempt_id":Uuid::new_v4().to_string(),
        "client_capabilities":["server_stop_requested"],
        "config":{
            "input_audio_format":"pcm16","sample_rate_hz":RATE,"num_channels":1,
            "max_buffer_size_bytes":4194304,"max_utterance_duration_ms":30000,
            "session_ttl_ms":300000,"provider_mode":"streaming_sse","transcript_delivery_mode":"segment",
            "vad":{"type":"server_vad","threshold":0.5,"prefix_padding_ms":300,"silence_duration_ms":500}
        }
    })
}
async fn send(ws:&mut WebSocketConnection,data:Value)->Result<()>{
    timeout(Duration::from_secs(6),ws.send(Message::Text(data.to_string().into()))).await
        .map_err(|_|"发送录音时网络超时。")?.map_err(|_|INTERRUPTED)
}
enum Input{Audio(String,usize),Finish,Invalid}
fn input()->Result<(Header,mpsc::Receiver<Input>)>{
    // 阻塞管道放在独立线程读取。视图取消时结束子进程，不在管道关闭后自动提交。
    let mut input=io::BufReader::new(io::stdin());
    let mut header=String::new();
    input.by_ref().take(4097).read_line(&mut header).map_err(|_|"无法读取会话参数。")?;
    if header.len()>4096||!header.ends_with('\n'){return Err("会话参数不完整。")}
    let h:Header=serde_json::from_str(&header).map_err(|_|"流式听写参数无效。")?;
    let (tx,rx)=mpsc::channel(120);
    std::thread::spawn(move||{
        loop{
            let mut line=String::new();
            if !matches!(input.by_ref().take(12289).read_line(&mut line),Ok(1..)) {break}
            if line.len()>12288||!line.ends_with('\n'){let _=tx.blocking_send(Input::Invalid);break}
            let clean=line.trim_end();
            if clean=="!"{let _=tx.blocking_send(Input::Finish);break}
            let Ok(bytes)=STANDARD.decode(clean) else{let _=tx.blocking_send(Input::Invalid);break};
            if bytes.is_empty()||bytes.len()>MAX_FRAME||bytes.len()%2!=0{
                let _=tx.blocking_send(Input::Invalid);break
            }
            if tx.blocking_send(Input::Audio(clean.to_string(),bytes.len())).is_err(){break}
        }
    });
    Ok((h,rx))
}

async fn live()->Result<String>{
    let (header,mut rx)=input()?;
    let mut ws=timeout(Duration::from_secs(14),connect(header)).await.map_err(|_|"流式听写连接超时。")??;
    send(&mut ws,start_packet()).await?;
    let mut ready=false;
    let mut closing=false;
    let mut bytes=0usize;
    let mut transcript=Transcript::default();
    let mut previous=String::new();
    let mut deadline=Instant::now()+Duration::from_secs(12);
    loop{
        tokio::select!{
            _=tokio::time::sleep_until(deadline)=>return Err(if closing{"等待听写定稿超时。"}else{"流式听写会话超时。"}),
            cmd=rx.recv(),if ready&&!closing=>{
                match cmd{
                    Some(Input::Audio(data,n))=>{
                        bytes+=n;
                        if bytes>LIMIT{return Err("已达到三分钟录音上限。")}
                        send(&mut ws,json!({"type":"audio.append","audio":data})).await?;
                    }
                    Some(Input::Finish)=>{
                        if bytes<RATE*2/5{return Err("录音太短，请再说一次。")}
                        // 尾部补 250 毫秒静音，让服务端处理尚未结束的语段。
                        send(&mut ws,json!({"type":"audio.append","audio":STANDARD.encode(vec![0u8;RATE/2])})).await?;
                        send(&mut ws,json!({"type":"session.close"})).await?;
                        closing=true;deadline=Instant::now()+Duration::from_secs(18);
                    }
                    Some(Input::Invalid)=>return Err("音频帧格式不正确。"),
                    None=>return Err("听写已取消。"),
                }
            }
            msg=ws.next()=>{
                let raw=match msg{
                    Some(Ok(Message::Text(raw)))=>raw.to_string(),
                    Some(Ok(Message::Binary(raw)))=>String::from_utf8(raw.to_vec()).map_err(|_|"听写结果格式无效。")?,
                    Some(Ok(Message::Ping(_)))=>{ws.flush().await.map_err(|_|INTERRUPTED)?;continue},
                    Some(Ok(Message::Close(_)))|None=>{
                        if closing&&!transcript.pending()&&!previous.is_empty(){break}
                        return Err(INTERRUPTED)
                    }
                    Some(Err(_))=>return Err(INTERRUPTED),
                    _=>continue
                };
                let e:Value=serde_json::from_str(&raw).map_err(|_|"无法解析流式听写响应。")?;
                match e["type"].as_str().unwrap_or_default(){
                    "session.started"=>{
                        ready=true;
                        deadline=Instant::now()+Duration::from_secs(214);
                        emit("connected",match e["session"]["config"]["transcript_delivery_mode"].as_str(){
                            Some("segment")=>"segment",Some("delta")=>"delta",Some("final_only")=>"final_only",_=>"live"
                        })?;
                    }
                    "session.stop_requested"=>if !closing{emit("requestStop","")?},
                    "speech.started"|"speech.stopped"=>{transcript.apply(&e);}
                    "transcript.segment"|"transcript.final"|"transcript.delta"=>{
                        if transcript.apply(&e){
                            let text=transcript.render();
                            if text.len()>65536{return Err("听写内容过长，请分段录入。")}
                            if text!=previous{
                                let kind=if e["type"]=="transcript.final"{"settled"}else{"partial"};
                                emit(kind,&text)?;previous=text;
                            }
                        }
                    }
                    "session.updated" if e["session"]["status"]=="closed"=>{
                        if !closing{return Err(INTERRUPTED)}
                        if transcript.pending(){return Err("未收到全部语段的定稿。")}
                        break
                    }
                    "transcript.failed"=>return Err("部分语音未能完成转写。"),
                    "session.error" if e["fatal"]!=false=>return Err("服务端未能完成本次流式听写。"),
                    "error"=>return Err("流式听写请求未被接受。"),
                    _=>{}
                }
            }
        }
    }
    let _=timeout(Duration::from_millis(450),ws.close()).await;
    if previous.trim().is_empty(){return Err("没有听清，请再说一次。")}
    Ok(previous)
}
#[tokio::main(flavor="current_thread")]
async fn main(){
    std::panic::set_hook(Box::new(|_|{}));
    codex_utils_rustls_provider::ensure_rustls_crypto_provider();
    match live().await{
        Ok(text)=>{let _=emit("text",&text);}
        Err(message)=>{let _=emit("error",message);std::process::exit(1)}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn order_revision_and_final() {
        let mut t=Transcript::default();
        t.apply(&json!({"type":"speech.started","utterance_id":"a"}));
        t.apply(&json!({"type":"speech.started","utterance_id":"b"}));
        t.apply(&json!({"type":"transcript.segment","utterance_id":"b","text":"天气","revision":1}));
        t.apply(&json!({"type":"transcript.segment","utterance_id":"a","text":"今天","revision":2}));
        assert_eq!(t.render(),"今天天气");
        assert!(!t.apply(&json!({"type":"transcript.segment","utterance_id":"a","text":"旧版","revision":1})));
        t.apply(&json!({"type":"transcript.final","utterance_id":"a","text":"今天","revision":3}));
        assert!(!t.apply(&json!({"type":"transcript.segment","utterance_id":"a","text":"迟到","revision":4})));
        assert!(t.pending());
        t.apply(&json!({"type":"transcript.final","utterance_id":"b","text":"天气晴朗。","revision":2}));
        t.apply(&json!({"type":"transcript.final","utterance_id":"b","text":"天气晴朗。","revision":2}));
        assert_eq!(t.render(),"今天天气晴朗。");
        assert!(!t.pending());
    }
    #[test]
    fn english_and_empty() {
        let mut t=Transcript::default();
        for (id,s) in [("a","Hello"),("b",""),("c","world.")]{
            t.apply(&json!({"type":"transcript.final","utterance_id":id,"text":s,"revision":1}));
        }
        assert_eq!(t.render(),"Hello world.");
    }
    #[test]
    fn no_audio_on_setup(){
        let info=start_packet();
        assert_eq!(info["config"]["input_audio_format"],"pcm16");
        assert_eq!(info["config"]["sample_rate_hz"],16000);
        assert!(info.get("conversation_id").is_none()&&info.get("audio").is_none());
        assert!(serde_json::from_str::<Header>(r#"{"endpoint":"https://example.invalid"}"#).is_err());
    }
}
