//! WinMM 16 kHz 单声道 PCM16 录音。音频仅常驻于有界缓冲与匿名管道。
//! 由用户点击开始后才创建设备，取消和退出只释放音频，不会自动上传。
use crate::Result;
use std::cell::UnsafeCell;
use std::ptr::{addr_of, null, null_mut};
use std::time::Instant;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_FAILED, WAIT_OBJECT_0};
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use zeroize::{Zeroize, Zeroizing};

pub const RATE: usize = 16_000;
pub const LIMIT: usize = RATE * 2 * 180;
pub const FRAME: usize = RATE * 2 * 80 / 1000;
const DEPTH: usize = 8;
const HEADER: u32 = size_of::<WAVEHDR>() as u32;
const FAILED: &str = "无法使用默认录音设备，请检查麦克风连接和桌面应用权限。";

#[repr(align(8))]
struct Slot {
    header: UnsafeCell<WAVEHDR>,
    data: UnsafeCell<[u8; FRAME]>,
}

impl Slot {
    fn allocate() -> Box<Self> {
        let slot = Box::new(Self {
            header: UnsafeCell::new(WAVEHDR::default()),
            data: UnsafeCell::new([0; FRAME]),
        });
        // 初始化完成后仅移动 Box，不移动驱动持有的头和音频缓冲区。
        unsafe {
            (*slot.header.get()).lpData = slot.data.get().cast();
            (*slot.header.get()).dwBufferLength = FRAME as u32;
        }
        slot
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.data.get_mut().zeroize()
    }
}

pub trait Source {
    fn poll(&mut self, closing: bool, send: impl FnMut(&[u8]) -> Result<()>) -> Result<bool>;
}

pub struct Microphone {
    handle: HWAVEIN,
    event: HANDLE,
    // 数据块的位置在 waveInPrepareHeader 到 waveInUnprepareHeader 之间必须固定。
    slots: Vec<Box<Slot>>,
    index: usize,
    total: usize,
    started: Instant,
}

fn check(result: u32) -> Result<()> {
    if result == 0 { Ok(()) } else { Err(FAILED) }
}

impl Microphone {
    pub fn open() -> Result<Self> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: RATE as u32,
            nAvgBytesPerSec: (RATE * 2) as u32,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut mic = Self {
            handle: null_mut(),
            event: null_mut(),
            slots: Vec::with_capacity(DEPTH),
            index: 0,
            total: 0,
            started: Instant::now(),
        };
        // 设备和内核事件的所有权交给当前对象。中途任何错误都由 Drop 回收已准备的块。
        unsafe {
            mic.event = CreateEventW(null(), 0, 0, null());
            if mic.event.is_null() {
                return Err(FAILED);
            }
            check(waveInOpen(
                &mut mic.handle,
                WAVE_MAPPER,
                &format,
                mic.event as usize,
                0,
                CALLBACK_EVENT,
            ))?;
            for _ in 0..DEPTH {
                let slot = Slot::allocate();
                let header = slot.header.get();
                check(waveInPrepareHeader(mic.handle, header, HEADER))?;
                mic.slots.push(slot);
                check(waveInAddBuffer(mic.handle, header, HEADER))?;
            }
            check(waveInStart(mic.handle))?;
        }
        mic.started = Instant::now();
        Ok(mic)
    }

    fn drain(&mut self, closing: bool, mut send: impl FnMut(&[u8]) -> Result<()>) -> Result<bool> {
        for _ in 0..DEPTH {
            let slot = &self.slots[self.index];
            let hdr = slot.header.get();
            // WinMM 仅在完成标志可见后移交这一块，回调期间不重新提交。
            unsafe {
                let flags = addr_of!((*hdr).dwFlags).read_volatile();
                if flags & WHDR_DONE == 0 {
                    break;
                }
                let length = addr_of!((*hdr).dwBytesRecorded).read_volatile() as usize;
                let size = length.min(FRAME).min(LIMIT - self.total) & !1;
                if size > 0 {
                    let data = std::slice::from_raw_parts(slot.data.get().cast::<u8>(), size);
                    send(data)?;
                    self.total += size;
                }
                if !closing && self.total < LIMIT {
                    check(waveInAddBuffer(self.handle, hdr, HEADER))?
                }
            }
            self.index = (self.index + 1) % DEPTH;
            if self.total >= LIMIT {
                return Ok(true);
            }
        }
        Ok(closing)
    }
}

impl Source for Microphone {
    fn poll(&mut self, closing: bool, send: impl FnMut(&[u8]) -> Result<()>) -> Result<bool> {
        if closing {
            // reset 将尚未填满的块也交还，避免最后几个音节被截去。
            unsafe {
                check(waveInStop(self.handle))?;
                check(waveInReset(self.handle))?;
            }
            return self.drain(true, send);
        }
        let signal = unsafe { WaitForSingleObject(self.event, 28) };
        if signal == WAIT_FAILED {
            return Err(FAILED);
        }
        if self.started.elapsed().as_millis() > 3500 && self.total == 0 {
            return Err("未收到录音帧，请检查默认输入设备。");
        }
        if signal == WAIT_OBJECT_0 {
            self.drain(false, send)
        } else {
            Ok(false)
        }
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // 先停止并归还设备所有缓冲区，再释放事件。驱动仍持有块时不得提前释放底层内存。
        unsafe {
            if !self.handle.is_null() {
                waveInReset(self.handle);
                for slot in self.slots.drain(..) {
                    if waveInUnprepareHeader(self.handle, slot.header.get(), HEADER) != 0 {
                        std::mem::forget(slot);
                    }
                }
                if waveInClose(self.handle) != 0 {
                    return;
                }
            }
            if !self.event.is_null() {
                CloseHandle(self.event);
            }
        }
    }
}

pub fn wav(pcm: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if pcm.len() < RATE * 2 / 5 {
        return Err("录音太短，未发送。");
    }
    if pcm.len() > LIMIT || !pcm.len().is_multiple_of(2) {
        return Err("录音格式或时长超出限制。");
    }
    let mut body = Zeroizing::new(Vec::with_capacity(pcm.len() + 44));
    body.extend_from_slice(b"RIFF");
    body.extend_from_slice(&((pcm.len() + 36) as u32).to_le_bytes());
    body.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    body.extend_from_slice(&(RATE as u32).to_le_bytes());
    body.extend_from_slice(&((RATE * 2) as u32).to_le_bytes());
    body.extend_from_slice(b"\x02\0\x10\0data");
    body.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    body.extend_from_slice(pcm);
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_and_limits() {
        assert_eq!(HEADER, 48);
        assert_eq!(FRAME, 2560);
        assert!(wav(&[0; 6399]).is_err());
        assert!(wav(&[0; 6401]).is_err());
        let pcm = vec![0; RATE * 2];
        let result = wav(&pcm).unwrap();
        assert_eq!(&result[..4], b"RIFF");
        assert_eq!(&result[8..16], b"WAVEfmt ");
        assert_eq!(&result[24..28], &16_000u32.to_le_bytes());
        assert_eq!(&result[28..32], &32_000u32.to_le_bytes());
        assert_eq!(&result[36..40], b"data");
        assert_eq!(&result[40..44], &32000u32.to_le_bytes());
        assert_eq!(&result[44..], pcm.as_slice());
        assert!(wav(&vec![0; LIMIT + 2]).is_err());
    }
}
