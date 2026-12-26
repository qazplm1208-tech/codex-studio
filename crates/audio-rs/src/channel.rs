//! Rust 管道客户端。只会启动同一目录内安装的两个固定听写助手，绝不接收外部程序路径。
//! 读写线程均有上限。控制线程即使网络慢或写管道阻塞也能取消子进程。
use crate::record::{self, Source};
use crate::{CANCELLED, Command, Result, control, emit};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command as Process, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const MAX_BUFFER: usize = 1280 * 1024;
const MAX_PACKET: u64 = 256 * 1024;
const BROKEN: &str = "与听写服务的连接已中断，请重新听写。";
const SLOW: &str = "网络连接过慢，已停止实时听写。";
const INVALID: &str = "听写服务应答不完整，未采用这次结果。";
const MISSING: &str = "未找到安装目录中的听写模块，请核对安装文件。";

enum WriteCommand {
    Frame(Zeroizing<Vec<u8>>),
    Commit,
    Clip(Zeroizing<Vec<u8>>),
}

fn helper(streaming: bool) -> Result<PathBuf> {
    let me = std::env::current_exe().map_err(|_| MISSING)?;
    let here = me.parent().ok_or(MISSING)?;
    let bin = here.join(if streaming {
        "studio-dictation-stream.exe"
    } else {
        "studio-transcribe.exe"
    });
    let meta = std::fs::symlink_metadata(&bin).map_err(|_| MISSING)?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 {
        return Err(MISSING);
    }
    Ok(bin)
}

struct Connection {
    child: Child,
    input: Sender<WriteCommand>,
    output: Receiver<Result<Value>>,
}

impl Connection {
    fn launch(streaming: bool, header: &Value) -> Result<Self> {
        let bin = helper(streaming)?;
        let mut request = Process::new(&bin);
        request
            .current_dir(bin.parent().ok_or(MISSING)?)
            .creation_flags(0x0800_0000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // 自定义网关只使用公开地址和 WAV，不传递任何用户登录变量。
        if header["mode"] == "gateway" {
            request.env_clear();
            for name in [
                "SystemRoot",
                "WINDIR",
                "USERPROFILE",
                "TEMP",
                "TMP",
                "LOCALAPPDATA",
                "PROGRAMDATA",
            ] {
                if let Some(v) = std::env::var_os(name) {
                    request.env(name, v);
                }
            }
        }
        let mut bytes = serde_json::to_vec(header).map_err(|_| INVALID)?;
        bytes.push(b'\n');
        if bytes.len() > 4096 {
            return Err("听写参数过长，请核对网关和工作区。");
        }
        let mut child = request.spawn().map_err(|_| MISSING)?;
        let mut pipe = child.stdin.take().ok_or(BROKEN)?;
        let mut replies = BufReader::new(child.stdout.take().ok_or(BROKEN)?);
        let (tx, rx) = bounded(400);
        let (send, recv) = bounded(96);
        let service = Self {
            child,
            input: tx,
            output: recv,
        };
        let write_error = send.clone();
        thread::Builder::new()
            .name("studio-voice-input".into())
            .spawn(move || {
                let mut writer = || -> std::io::Result<()> {
                    pipe.write_all(&bytes)?;
                    while let Ok(command) = rx.recv() {
                        match command {
                            WriteCommand::Frame(data) => pipe.write_all(&data)?,
                            WriteCommand::Commit => {
                                pipe.write_all(b"!\n")?;
                                break;
                            }
                            WriteCommand::Clip(data) => {
                                pipe.write_all(&data)?;
                                break;
                            }
                        }
                    }
                    Ok(())
                };
                if writer().is_err() {
                    let _ = write_error.try_send(Err(BROKEN));
                }
            })
            .map_err(|_| BROKEN)?;
        thread::Builder::new()
            .name("studio-voice-output".into())
            .spawn(move || {
                loop {
                    let mut line = Zeroizing::new(Vec::new());
                    let bytes = replies
                        .by_ref()
                        .take(MAX_PACKET + 1)
                        .read_until(b'\n', &mut line);
                    if matches!(bytes, Ok(0)) {
                        break;
                    }
                    if bytes.is_err()
                        || line.len() > MAX_PACKET as usize
                        || line.last() != Some(&b'\n')
                    {
                        let _ = send.send(Err(INVALID));
                        break;
                    }
                    let parsed = serde_json::from_slice::<Value>(&line).map_err(|_| INVALID);
                    if send.send(parsed).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| BROKEN)?;
        Ok(service)
    }

    fn push(&self, v: WriteCommand) -> Result<()> {
        self.input.try_send(v).map_err(|_| SLOW)
    }

    fn finish(&mut self, controls: &Receiver<Command>) -> Result<()> {
        for _ in 0..100 {
            control(controls)?;
            if let Some(status) = self.child.try_wait().map_err(|_| BROKEN)? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(BROKEN)
                };
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err(BROKEN)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // 父窗口关闭或取消时不能向客户端发送结束提交标记。
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

fn safe_text(v: &Value) -> Result<&str> {
    let s = v["text"].as_str().ok_or(INVALID)?;
    if s.len() > 65536 || s.contains('\0') {
        return Err(INVALID);
    }
    Ok(s)
}

fn backend_error(message: Option<&str>) -> &'static str {
    let raw = message.unwrap_or_default();
    if raw.contains("登录") || raw.contains("账号") || raw.contains("工作区") {
        "听写服务无法确认当前账号或工作区，请核对登录状态。"
    } else if raw.contains("额度") || raw.contains("频率") {
        "转写服务达到用量或频率限制，请稍后重试。"
    } else if raw.contains("超时") {
        "语音转写服务响应超时，请重试。"
    } else if raw.contains("服务未提供") || raw.contains("不可用") || raw.contains("不支持")
    {
        "此服务未提供所选的转写模式，请在设置中更换听写模式。"
    } else if raw.contains("没有听清") || raw.contains("没有识别") {
        "未识别到语音，请重试。"
    } else {
        "听写服务未能完成转写，请核对服务设置和网络。"
    }
}

fn collect_clip(mut mic: impl Source, rx: &Receiver<Command>) -> Result<Zeroizing<Vec<u8>>> {
    let start = Instant::now();
    let mut pcm = Zeroizing::new(Vec::with_capacity(32_000));
    loop {
        let stop = control(rx)?;
        let done = mic.poll(stop, |chunk| {
            if pcm.len() + chunk.len() > record::LIMIT {
                return Err("录音超出三分钟，已取消。");
            }
            pcm.extend_from_slice(chunk);
            Ok(())
        })?;
        if done {
            if !stop {
                return Err("已达到录音上限，本次未上传。");
            }
            break;
        }
        if start.elapsed() >= crate::NEVER {
            return Err("已达到录音上限，本次未上传。");
        }
    }
    drop(mic);
    record::wav(&pcm)
}

fn once(mic: impl Source, rx: &Receiver<Command>, header: &Value) -> Result<String> {
    let data = collect_clip(mic, rx)?;
    control(rx)?;
    let mut service = Connection::launch(false, header)?;
    control(rx)?;
    service.push(WriteCommand::Clip(data))?;
    let start = Instant::now();
    loop {
        control(rx)?;
        if start.elapsed() > Duration::from_secs(70) {
            return Err("音频转写超时，原输入内容已保留。");
        }
        match service.output.recv_timeout(Duration::from_millis(40)) {
            Ok(message) => {
                let reply = message?;
                if reply["ok"] != true {
                    return Err(backend_error(reply["error"].as_str()));
                }
                let value = safe_text(&reply)?.trim();
                if value.is_empty() {
                    return Err("未识别到语音，请重试。");
                }
                service.finish(rx)?;
                return Ok(value.to_owned());
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(_) => return Err(BROKEN),
        }
    }
}

#[derive(Default)]
struct Live {
    queue: VecDeque<Zeroizing<Vec<u8>>>,
    bytes: usize,
    sent: usize,
    connected: bool,
    closed: bool,
}

impl Live {
    fn record(&mut self, pcm: &[u8]) -> Result<()> {
        if pcm.is_empty()
            || !pcm.len().is_multiple_of(2)
            || pcm.len() > 8192
            || self.sent + pcm.len() > record::LIMIT
            || self.closed
        {
            return Err("录音帧格式或时长不正确。");
        }
        let mut encoded = Zeroizing::new(STANDARD.encode(pcm).into_bytes());
        encoded.push(b'\n');
        if self.bytes + encoded.len() > MAX_BUFFER {
            return Err(SLOW);
        }
        self.sent += pcm.len();
        self.bytes += encoded.len();
        self.queue.push_back(encoded);
        Ok(())
    }
    fn drain(
        &mut self,
        stopped: bool,
        mut send: impl FnMut(WriteCommand) -> Result<()>,
    ) -> Result<()> {
        if !self.connected || self.closed {
            return Ok(());
        }
        while let Some(frame) = self.queue.pop_front() {
            self.bytes -= frame.len();
            send(WriteCommand::Frame(frame))?;
        }
        if stopped {
            if self.sent == 0 {
                return Err("没有录到声音，已取消。");
            }
            self.closed = true;
            send(WriteCommand::Commit)?;
        }
        Ok(())
    }
}

fn stream(mic: impl Source, rx: &Receiver<Command>, header: &Value) -> Result<String> {
    let mut source = Some(mic);
    let mut service = Connection::launch(true, header)?;
    let mut live = Live::default();
    let start = Instant::now();
    let mut finishing = None;
    let mut stop = false;
    loop {
        stop |= control(rx)? || start.elapsed().as_millis() >= 179500;
        loop {
            let item = match service.output.try_recv() {
                Ok(value) => value?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Err(BROKEN),
            };
            match item["type"].as_str() {
                Some("connected") => live.connected = true,
                Some("requestStop") => stop = true,
                Some("partial" | "settled") => emit("partial", safe_text(&item)?)?,
                Some("text") if live.closed => {
                    let text = safe_text(&item)?.trim();
                    if text.is_empty() {
                        return Err("没有识别到语音，请重试。");
                    }
                    service.finish(rx)?;
                    return Ok(text.to_owned());
                }
                Some("error") => return Err(backend_error(item["text"].as_str())),
                _ => return Err(INVALID),
            }
        }
        if !live.connected && start.elapsed() > Duration::from_secs(28) {
            return Err("流式听写连接超时。");
        }
        if finishing.is_some_and(|t: Instant| t.elapsed() > Duration::from_secs(24)) {
            return Err("等待流式听写定稿超时。");
        }
        if let Some(m) = &mut source {
            if m.poll(stop, |chunk| live.record(chunk))? {
                source.take();
            }
        } else {
            thread::sleep(Duration::from_millis(20));
        }
        stop |= control(rx)?;
        live.drain(source.is_none(), |packet| service.push(packet))?;
        if live.closed && finishing.is_none() {
            finishing = Some(Instant::now())
        }
    }
}

pub fn dictate(
    mode: &str,
    route: &studio_audio::route::Route,
    rx: &Receiver<Command>,
) -> Result<String> {
    let header = route.header(mode)?;
    if control(rx)? {
        return Err(CANCELLED);
    }
    if mode == "local" {
        return crate::offline::listen(rx, false);
    }
    helper(mode == "stream")?;
    let mic = record::Microphone::open()?;
    if control(rx)? {
        return Err(CANCELLED);
    }
    emit("started", &route.label)?;
    if mode == "stream" {
        stream(mic, rx, &header)
    } else {
        once(mic, rx, &header)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_stream() {
        let mut live = Live::default();
        let frame = [0x43u8; record::FRAME];
        live.record(&frame).unwrap();
        live.drain(false, |_| panic!("连接就绪前不得发送")).unwrap();
        assert!(!live.queue.is_empty());
        live.connected = true;
        live.record(&frame[..234]).unwrap();
        let mut frames = 0;
        let mut done = 0;
        live.drain(true, |packet| {
            match packet {
                WriteCommand::Frame(bytes) => {
                    let decoded = STANDARD.decode(&bytes[..bytes.len() - 1]).unwrap();
                    assert_eq!(
                        decoded,
                        if frames == 0 {
                            &frame[..]
                        } else {
                            &frame[..234]
                        }
                    );
                    frames += 1;
                }
                WriteCommand::Commit => done += 1,
                _ => panic!("错误的音频通道"),
            }
            Ok(())
        })
        .unwrap();
        assert_eq!((frames, done), (2, 1));
        assert!(live.queue.is_empty());
        live.drain(true, |_| panic!("禁止重复提交")).unwrap();
        assert!(live.record(&frame).is_err());
        let mut delayed = Live::default();
        assert!((0..420).any(|_| delayed.record(&frame) == Err(SLOW)));
        assert!(delayed.bytes <= MAX_BUFFER)
    }
    struct Fake;
    impl Source for Fake {
        fn poll(
            &mut self,
            closing: bool,
            mut send: impl FnMut(&[u8]) -> Result<()>,
        ) -> Result<bool> {
            assert!(closing);
            for _ in 0..4 {
                send(&[13; record::FRAME])?;
            }
            Ok(true)
        }
    }
    #[test]
    fn clip_uses_explicit_stop() {
        let (tx, rx) = bounded(2);
        tx.send(Command::Stop).unwrap();
        let pcm = collect_clip(Fake, &rx).unwrap();
        assert_eq!(pcm.len(), 44 + 4 * record::FRAME);
        tx.send(Command::Cancel).unwrap();
        assert_eq!(collect_clip(Fake, &rx).unwrap_err(), CANCELLED);
        drop(tx);
        assert_eq!(collect_clip(Fake, &rx).unwrap_err(), CANCELLED);
    }
}
