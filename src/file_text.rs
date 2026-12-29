//! The reader can preview lossy input. Editing must be reversible.
const BOM: &[u8] = b"\xef\xbb\xbf";

pub fn normalize(source: &str) -> String {
    if !source.contains('\r') {
        return source.to_owned();
    }
    source.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn decode(bytes: &[u8]) -> Result<String, &'static str> {
    let source = std::str::from_utf8(bytes.strip_prefix(BOM).unwrap_or(bytes))
        .map_err(|_| "文件不是 UTF-8，无法安全编辑或另存为")?;
    // SetWindowTextW consumes a NUL-terminated string, including in Unicode mode.
    if source.contains('\0') {
        return Err("文件含有空字符，无法安全编辑或另存为");
    }
    Ok(normalize(source))
}

pub fn encode(source: &str, saved: Option<&str>, baseline: Option<&[u8]>) -> Vec<u8> {
    if let Some(bytes) = baseline
        && saved == Some(source)
    {
        return bytes.to_vec();
    }
    let original = baseline.unwrap_or_default();
    let mut bytes = Vec::with_capacity(source.len() + BOM.len());
    if original.starts_with(BOM) {
        bytes.extend_from_slice(BOM);
    }
    let ending: &[u8] = if baseline.is_none() || original.windows(2).any(|w| w == b"\r\n") {
        b"\r\n"
    } else if original.contains(&b'\r') && !original.contains(&b'\n') {
        b"\r"
    } else {
        b"\n"
    };
    for line in source.split_inclusive('\n') {
        if let Some(content) = line.strip_suffix('\n') {
            bytes.extend_from_slice(content.as_bytes());
            bytes.extend_from_slice(ending);
        } else {
            bytes.extend_from_slice(line.as_bytes());
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_nul_and_invalid_utf8_before_loading_the_editor() {
        for bytes in [
            &b"before\0after"[..],
            b"\xef\xbb\xbf\0",
            b"\xff",
            b"\xe4\xb8",
        ] {
            assert!(decode(bytes).is_err());
        }
        assert_eq!(decode("前�后".as_bytes()).unwrap(), "前�后");
    }

    #[test]
    fn unchanged_copy_is_byte_exact_even_with_mixed_line_endings() {
        let bytes = "\u{feff}甲\r\n乙\r丙\n😀\n".as_bytes();
        let source = decode(bytes).unwrap();
        assert_eq!(source, "甲\n乙\n丙\n😀\n");
        assert_eq!(encode(&source, Some(&source), Some(bytes)), bytes);
    }

    #[test]
    fn changed_text_keeps_bom_and_original_newline_style() {
        for ending in ["\n", "\r", "\r\n"] {
            for prefix in ["", "\u{feff}"] {
                let old = format!("{prefix}甲{ending}");
                let expected = format!("{prefix}甲{ending}乙{ending}");
                assert_eq!(
                    encode("甲\n乙\n", Some("甲\n"), Some(old.as_bytes())),
                    expected.as_bytes()
                );
            }
        }
        assert_eq!(encode("甲\n乙", None, None), "甲\r\n乙".as_bytes());
        assert_eq!(encode("", Some("x"), Some(b"\xef\xbb\xbfx")), BOM);
    }
}
