//! Windows 本地听写使用进程内 SAPI，语言优先普通话，识别过程不创建临时音频文件。
use crate::{Command, NEVER, Result, control, emit};
use crossbeam_channel::Receiver;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Media::Audio::WAVEFORMATEX;
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::*;
use windows::core::{GUID, IUnknown, Interface, PCWSTR, PWSTR, w};

const NOT_AVAILABLE: &str = "无法启动本机听写，请检查 Windows 语音识别语言包和默认麦克风权限。";
const INTERRUPTED: &str = "本机语音识别中断，请检查输入设备。";
const WAVE_FORMAT: GUID = GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);

struct Apartment;

impl Apartment {
    fn open() -> Result<Self> {
        // 独立服务只在处理本地听写时进入 COM 公寓，所有 COM 引用均先于公寓释放。
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|_| NOT_AVAILABLE)?;
        Ok(Apartment)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn create<T: Interface>(id: &GUID) -> Result<T> {
    unsafe { CoCreateInstance(id, None, CLSCTX_INPROC_SERVER) }.map_err(|_| NOT_AVAILABLE)
}

fn chinese(category: PCWSTR) -> Option<ISpObjectToken> {
    let c: ISpObjectTokenCategory = create(&SpObjectTokenCategory).ok()?;
    unsafe {
        c.SetId(category, false).ok()?;
        let selected = c.EnumTokens(w!("Language=804"), PCWSTR::null()).ok()?;
        selected.Item(0).ok()
    }
}

fn memory_stream() -> Result<ISpStream> {
    let format = WAVEFORMATEX {
        wFormatTag: 1,
        nChannels: 1,
        nSamplesPerSec: 16000,
        nAvgBytesPerSec: 32000,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    // 语音自检专用的内存流，既不加载麦克风，也不会向扬声器播放声音。
    let stream: ISpStream = create(&SpStream)?;
    unsafe {
        let data = CreateStreamOnHGlobal(HGLOBAL::default(), true).map_err(|_| NOT_AVAILABLE)?;
        stream
            .SetBaseStream(&data, &WAVE_FORMAT, &format)
            .map_err(|_| NOT_AVAILABLE)?;
    }
    Ok(stream)
}

fn sample() -> Result<ISpStream> {
    let stream = memory_stream()?;
    let voice: ISpVoice = create(&SpVoice)?;
    unsafe {
        voice.SetOutput(&stream, false).map_err(|_| NOT_AVAILABLE)?;
        let token = chinese(SPCAT_VOICES);
        if let Some(token) = &token {
            voice.SetVoice(token).map_err(|_| NOT_AVAILABLE)?
        }
        let text = if token.is_some() {
            w!("今天的天气很好，我们一起去公园散步。")
        } else {
            w!("The weather is nice today.")
        };
        voice
            .Speak(text, SPF_DEFAULT.0 as u32, None)
            .map_err(|_| NOT_AVAILABLE)?;
        drop(voice);
        stream
            .Seek(0, STREAM_SEEK_SET, None)
            .map_err(|_| NOT_AVAILABLE)?;
    }
    Ok(stream)
}

fn recognizer(test: bool) -> Result<(ISpRecognizer, ISpRecoContext, ISpRecoGrammar)> {
    let engine: ISpRecognizer = create(&SpInprocRecognizer)?;
    unsafe {
        if let Some(recognizer) = chinese(SPCAT_RECOGNIZERS) {
            engine
                .SetRecognizer(&recognizer)
                .map_err(|_| NOT_AVAILABLE)?;
        }
        if test {
            let input = sample()?;
            engine.SetInput(&input, false).map_err(|_| NOT_AVAILABLE)?;
        } else {
            let input: ISpMMSysAudio = create(&SpMMAudioIn)?;
            engine.SetInput(&input, true).map_err(|_| NOT_AVAILABLE)?;
        }
        let context = engine.CreateRecoContext().map_err(|_| NOT_AVAILABLE)?;
        context.SetNotifyWin32Event().map_err(|_| NOT_AVAILABLE)?;
        let flags = [
            SPEI_RESERVED1,
            SPEI_RESERVED2,
            SPEI_HYPOTHESIS,
            SPEI_RECOGNITION,
            SPEI_END_SR_STREAM,
        ]
        .into_iter()
        .fold(0u64, |mask, kind| mask | (1u64 << kind.0));
        context
            .SetInterest(flags, flags)
            .map_err(|_| NOT_AVAILABLE)?;
        let grammar = context.CreateGrammar(1).map_err(|_| NOT_AVAILABLE)?;
        grammar
            .LoadDictation(PCWSTR::null(), SPLO_STATIC)
            .map_err(|_| NOT_AVAILABLE)?;
        grammar
            .SetDictationState(SPRS_ACTIVE)
            .map_err(|_| NOT_AVAILABLE)?;
        engine
            .SetRecoState(SPRST_ACTIVE_ALWAYS)
            .map_err(|_| NOT_AVAILABLE)?;
        Ok((engine, context, grammar))
    }
}

fn read_event(context: &ISpRecoContext) -> Result<Option<(SPEVENTENUM, String)>> {
    let mut event = SPEVENT::default();
    let mut fetched = 0;
    unsafe { context.GetEvents(1, &mut event, &mut fetched) }.map_err(|_| INTERRUPTED)?;
    if fetched == 0 {
        return Ok(None);
    }
    let kind = SPEVENTENUM(event._bitfield & 0xffff);
    let ty = SPEVENTLPARAMTYPE((event._bitfield as u32 >> 16) as i32);
    let data = event.lParam.0 as *mut core::ffi::c_void;
    let mut text = String::new();
    // GetEvents 转移参数引用。按事件携带的类型释放，即使只读了假设片段也不可泄漏引用。
    if !data.is_null() {
        unsafe {
            if ty == SPET_LPARAM_IS_OBJECT || ty == SPET_LPARAM_IS_TOKEN {
                let value = IUnknown::from_raw(data);
                if ty == SPET_LPARAM_IS_OBJECT
                    && (kind == SPEI_RECOGNITION || kind == SPEI_HYPOTHESIS)
                {
                    let result: ISpRecoResult = value.cast().map_err(|_| INTERRUPTED)?;
                    let mut raw = PWSTR::null();
                    result
                        .GetText(0, SPPR_ALL_ELEMENTS.0 as u32, true, &mut raw, None)
                        .map_err(|_| INTERRUPTED)?;
                    if !raw.is_null() {
                        let checked = raw.to_string();
                        CoTaskMemFree(Some(raw.0.cast()));
                        text = checked.map_err(|_| "无法读取本机语音结果。")?;
                    }
                }
            } else if ty == SPET_LPARAM_IS_POINTER || ty == SPET_LPARAM_IS_STRING {
                CoTaskMemFree(Some(data));
            }
        }
    }
    Ok(Some((kind, text)))
}

fn append(out: &mut String, text: &str) {
    let text = text.trim();
    if out.ends_with(|c: char| c.is_ascii_alphanumeric())
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
    {
        out.push(' ');
    }
    out.push_str(text)
}

pub fn listen(control_rx: &Receiver<Command>, test: bool) -> Result<String> {
    let _apartment = Apartment::open()?;
    let (engine, context, grammar) = recognizer(test)?;
    if !test {
        emit("started", "Windows 离线")?
    }
    let mut final_text = String::new();
    let mut prior = String::new();
    let start = Instant::now();
    let mut stopping = None;
    'outer: loop {
        let stop = control(control_rx)?;
        if stopping.is_none() && (stop || start.elapsed() >= NEVER) {
            unsafe { engine.SetRecoState(SPRST_INACTIVE) }.map_err(|_| INTERRUPTED)?;
            stopping = Some(Instant::now());
        }
        if test && start.elapsed() > Duration::from_secs(15) {
            return Err("内存语音自检超时。");
        }
        if stopping.is_some_and(|t| t.elapsed() > Duration::from_secs(4)) {
            break;
        }
        unsafe { context.WaitForNotifyEvent(48) }.map_err(|_| INTERRUPTED)?;
        while let Some((kind, text)) = read_event(&context)? {
            if kind == SPEI_END_SR_STREAM {
                break 'outer;
            }
            if text.is_empty() {
                continue;
            }
            let mut next = final_text.clone();
            append(&mut next, &text);
            if next.len() > 65536 {
                return Err("本次听写内容过长，请分段录入。");
            }
            if kind == SPEI_RECOGNITION {
                final_text.clone_from(&next)
            }
            if prior != next && !test {
                emit("partial", &next)?
            }
            prior = next;
        }
    }
    unsafe {
        let _ = grammar.SetDictationState(SPRS_INACTIVE);
        let _ = engine.SetRecoState(SPRST_INACTIVE_WITH_PURGE);
    }
    if final_text.is_empty() {
        return Err("没有识别到语音，请重试。");
    }
    Ok(final_text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn join_segments() {
        let mut result = String::new();
        for piece in ["中文", "语音", "测试", "Hello", "world"] {
            append(&mut result, piece)
        }
        assert_eq!(result, "中文语音测试Hello world")
    }
}
