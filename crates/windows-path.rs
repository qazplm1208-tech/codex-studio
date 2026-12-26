//! Windows 原生编译后端会使用短文件名。构建与打包校验必须识别同样的目录别名。
pub fn short_prefix(s: &str) -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetShortPathNameW(long: *const u16, short: *mut u16, n: u32) -> u32;
    }
    let input: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let n = unsafe { GetShortPathNameW(input.as_ptr(), std::ptr::null_mut(), 0) };
    if n == 0 || n > 32768 {
        return None;
    }
    let mut output = vec![0u16; n as usize];
    let size = unsafe { GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), n) };
    if size == 0 || size >= n {
        return None;
    }
    let name = String::from_utf16(&output[..size as usize]).ok()?;
    (!name.eq_ignore_ascii_case(s)).then_some(name)
}
