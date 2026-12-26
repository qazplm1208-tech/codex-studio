// 编译器诊断号 E432 也是合法的 UUID 分段。只跳过完整 UUID 内的四位分段；
// 同一行真正的错误、权限或警告仍由调用者的原规则判断。
pub(crate) fn diagnostic(pattern: &regex::Regex, input: &str) -> bool {
    let bytes = input.as_bytes();
    pattern.find_iter(input).any(|m| {
        let hit = m.as_str().as_bytes();
        if hit.len() != 4
            || !matches!(hit[0], b'e' | b'E')
            || !hit[1..].iter().all(u8::is_ascii_digit)
        {
            return true;
        }
        let inside = [9, 14, 19].into_iter().any(|offset| {
            let Some(begin) = m.start().checked_sub(offset) else {
                return false;
            };
            let Some(id) = bytes.get(begin..begin + 36) else {
                return false;
            };
            if begin > 0 && bytes[begin - 1].is_ascii_hexdigit()
                || bytes.get(begin + 36).is_some_and(u8::is_ascii_hexdigit)
            {
                return false;
            }
            id.iter().enumerate().all(|(i, v)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    *v == b'-'
                } else {
                    v.is_ascii_hexdigit()
                }
            })
        });
        !inside
    })
}
#[cfg(test)]
mod diagnostic_tests {
    use super::*;
    #[test]
    fn uuid_fragment_is_not_a_compiler_failure() {
        let p = regex::Regex::new(r"(?i)\bE[0-9]{3,6}\b|error|警告").unwrap();
        let id = "12b82728-e432-48dd-9876-1b2cea203231";
        for row in [
            id,
            "LOCAL_FIXED_12b82728-E432-48dd-9876-1b2cea203231",
            "12b82728-a231-e432-E123-1b2cea203231",
        ] {
            assert!(!diagnostic(&p, row));
            assert!(super::super::preview::diagnostics(row).is_empty());
        }
        for msg in [
            "E432",
            "error[E432]",
            "12b82728-e432-48dd-9876-1b2cea20323",
            "failed E321",
            "12b82728-e432-48dd-9876-1b2cea2032310",
        ] {
            assert!(diagnostic(&p, msg))
        }
        assert!(diagnostic(&p, &format!("{id} 警告")));
        assert!(diagnostic(&p, &format!("{id} E0425")));
    }
}
