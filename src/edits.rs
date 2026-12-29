//! Markdown edits in native Rich Edit coordinates (UTF-16, one CR per line).
use std::ops::Range;

#[derive(Clone, Copy)]
pub enum Format {
    Bold,
    Italic,
    Link,
}

pub struct Edit {
    pub replace: Range<usize>,
    pub text: Vec<u16>,
    pub select: Range<usize>,
}

fn spaces(unit: &u16) -> bool {
    char::from_u32(*unit as u32).is_some_and(char::is_whitespace)
}

fn boundary(text: &[u16], at: usize) -> bool {
    at <= text.len() && !matches!(text.get(at), Some(0xdc00..=0xdfff))
}

const STAR: u16 = b'*' as u16;

fn has_style(left: usize, right: usize, width: usize) -> bool {
    // A single italic toggle must not remove half of **bold**.
    left == right && left <= 3 && left & width != 0
}

pub fn format(text: &[u16], range: Range<usize>, style: Format) -> Option<Edit> {
    let original = text.get(range.clone())?;
    if !boundary(text, range.start) || !boundary(text, range.end) {
        return None;
    }
    let mut start = range.start;
    let mut end = range.end;
    if !original.is_empty() {
        start += original.iter().take_while(|u| spaces(u)).count();
        if start == end {
            return None;
        }
        end -= original.iter().rev().take_while(|u| spaces(u)).count();
    }
    let selected = &text[start..end];
    let width = match style {
        Format::Link => {
            let mut out = vec![b'[' as u16];
            out.extend_from_slice(selected);
            out.extend("]()".encode_utf16());
            let caret = if selected.is_empty() {
                start + 1
            } else {
                end + 3
            };
            return Some(Edit {
                replace: start..end,
                text: out,
                select: caret..caret,
            });
        }
        Format::Bold => 2,
        Format::Italic => 1,
    };

    let left = text[..start]
        .iter()
        .rev()
        .take_while(|&&c| c == STAR)
        .count();
    let right = text[end..].iter().take_while(|&&c| c == STAR).count();
    if has_style(left, right, width) {
        return Some(Edit {
            replace: start - width..end + width,
            text: selected.to_vec(),
            select: start - width..end - width,
        });
    }

    let inner_left = selected.iter().take_while(|&&c| c == STAR).count();
    let inner_right = selected.iter().rev().take_while(|&&c| c == STAR).count();
    if selected.len() > inner_left + inner_right && has_style(inner_left, inner_right, width) {
        return Some(Edit {
            replace: start..end,
            text: text[start + width..end - width].to_vec(),
            select: start..end - 2 * width,
        });
    }

    let mut out = vec![STAR; width];
    out.extend_from_slice(selected);
    out.resize(out.len() + width, STAR);
    Some(Edit {
        replace: start..end,
        text: out,
        select: start + width..end + width,
    })
}

/// Verify the native text still matches the normalized snapshot used to find
/// the ranges. No mutation is allowed until the complete plan is valid.
pub fn replacement(
    source: &[u16],
    snapshot: &[u16],
    ranges: impl Iterator<Item = Range<usize>> + Clone,
    insert: &[u16],
) -> Result<Edit, &'static str> {
    const STALE: &str = "正文已更改，请重新查找后再替换";
    const LARGE: &str = "替换内容过长，请缩小范围";
    if source.len() != snapshot.len()
        || !source
            .iter()
            .zip(snapshot)
            .all(|(&a, &b)| a == b || (a == 13 && b == 10))
    {
        return Err(STALE);
    }
    let start = ranges.clone().next().ok_or(STALE)?.start;
    let mut end = start;
    let mut size = 0usize;
    for r in ranges.clone() {
        if r.start < end
            || r.start >= r.end
            || !boundary(source, r.start)
            || !boundary(source, r.end)
        {
            return Err(STALE);
        }
        size = size
            .checked_add(r.start - end)
            .and_then(|n| n.checked_add(insert.len()))
            .ok_or(LARGE)?;
        if size > 64 * 1024 * 1024 {
            return Err(LARGE);
        }
        end = r.end;
    }
    if source.len() - (end - start) + size > i32::MAX as usize {
        return Err(LARGE);
    }
    let mut out = Vec::with_capacity(size + 1);
    let mut cursor = start;
    for r in ranges {
        out.extend_from_slice(&source[cursor..r.start]);
        out.extend_from_slice(insert);
        cursor = r.end;
    }
    let caret = start + out.len();
    Ok(Edit {
        replace: start..end,
        text: out,
        select: caret..caret,
    })
}

/// Continue an actual Markdown list only at the end of its source line.
/// Rich Edit coordinates use a single CR per newline.
pub fn list_enter(source: &str, caret: usize) -> Option<Edit> {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let mut units = 0;
    let mut line_start = 0;
    let mut end = source.len();
    for (i, c) in source.char_indices() {
        if units == caret {
            if c != '\n' {
                return None;
            }
            end = i;
            break;
        }
        units += c.len_utf16();
        if c == '\n' {
            line_start = i + 1;
        }
    }
    if units != caret {
        return None;
    }
    let line = &source[line_start..end];
    let item = line.trim_start_matches([' ', '\t', '>']);
    let prefix = &line[..line.len() - item.len()];
    let digits = item.bytes().take_while(u8::is_ascii_digit).count();
    let delimiter = *item.as_bytes().get(digits)?;
    let marker = match (digits, delimiter) {
        (0, b'-' | b'+' | b'*') => item[..1].to_owned(),
        (1..=9, b'.' | b')') => {
            let n = item[..digits].parse::<u32>().ok()?.checked_add(1)?;
            if n > 999_999_999 {
                return None;
            }
            format!("{n:0digits$}{}", delimiter as char)
        }
        _ => return None,
    };
    let tail = &item[digits + 1..];
    if !tail.starts_with([' ', '\t']) {
        return None;
    }
    let body = tail.trim_start_matches([' ', '\t']);
    let gap = &tail[..tail.len() - body.len()];
    let task = matches!(
        body.as_bytes(),
        [b'[', b'x' | b'X' | b' ', b']', b' ' | b'\t', ..]
    );
    let content = if task { &body[3..] } else { body };
    let marker_at = line_start + prefix.len();
    // The parser knows whether a plausible marker is inside code or a rule.
    if !Parser::new_ext(source, Options::ENABLE_TASKLISTS | Options::ENABLE_MATH)
        .into_offset_iter()
        .take_while(|(_, r)| r.start <= end)
        .any(|(e, r)| matches!(e, Event::Start(Tag::Item)) && r.start == marker_at)
    {
        return None;
    }
    if content.trim().is_empty() {
        let start = caret - item.encode_utf16().count();
        return Some(Edit {
            replace: start..caret,
            text: Vec::new(),
            select: start..start,
        });
    }
    let checked = if task { "[ ] " } else { "" };
    let text: Vec<_> = format!("\r{prefix}{marker}{gap}{checked}")
        .encode_utf16()
        .collect();
    let next = caret + text.len();
    Some(Edit {
        replace: caret..caret,
        text,
        select: next..next,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Format::*;
    fn apply(source: &str, range: Range<usize>, style: Format) -> (String, Range<usize>) {
        let mut text: Vec<_> = source.encode_utf16().collect();
        let edit = format(&text, range, style).unwrap();
        text.splice(edit.replace, edit.text);
        (String::from_utf16(&text).unwrap(), edit.select)
    }

    #[test]
    fn shortcuts_preserve_surrogates_cr_and_edge_spaces() {
        let original = "😀\r 甲乙 \r";
        let (bold, r) = apply(original, 3..8, Bold);
        assert_eq!(bold, "😀\r **甲乙** \r");
        assert_eq!(r, 6..8);
        assert_eq!(apply(&bold, r, Bold), (original.into(), 4..6));
        let units: Vec<_> = original.encode_utf16().collect();
        assert!(format(&units, 1..2, Bold).is_none());
        assert!(format(&units, 3..99, Bold).is_none());
        assert!(format(&units, 3..4, Bold).is_none());
    }

    #[test]
    fn toggles_nested_markers_and_full_selections() {
        assert_eq!(apply("**ab**", 2..4, Italic), ("***ab***".into(), 3..5));
        assert_eq!(apply("***ab***", 3..5, Bold), ("*ab*".into(), 1..3));
        assert_eq!(apply("**ab**", 0..6, Bold), ("ab".into(), 0..2));
        assert_eq!(apply("x", 1..1, Italic), ("x**".into(), 2..2));
        assert_eq!(apply("x**", 2..2, Italic), ("x".into(), 1..1));
    }

    #[test]
    fn link_caret_starts_at_missing_label_or_destination() {
        assert_eq!(apply("", 0..0, Link), ("[]()".into(), 1..1));
        assert_eq!(apply("😀你好", 2..4, Link), ("😀[你好]()".into(), 7..7));
    }

    #[test]
    fn replace_all_preserves_native_breaks_and_supports_deletion() {
        let text: Vec<_> = "甲\r😀甲".encode_utf16().collect();
        let snap: Vec<_> = "甲\n😀甲".encode_utf16().collect();
        let edit = replacement(&text, &snap, [0..1, 4..5].into_iter(), &[]).unwrap();
        assert_eq!(edit.replace, 0..5);
        assert_eq!(edit.select, 3..3);
        assert_eq!(String::from_utf16(&edit.text).unwrap(), "\r😀");
    }
    #[test]
    fn rejects_stale_overlapping_and_split_surrogate_ranges() {
        let text: Vec<_> = "😀xy".encode_utf16().collect();
        for range in [0..1, 3..5, 2..2] {
            assert!(replacement(&text, &text, std::iter::once(range), &[]).is_err());
        }
        assert!(replacement(&text, &text, [0..3, 2..4].into_iter(), &[]).is_err());
        assert!(replacement(&text, &text, std::iter::empty(), &[]).is_err());
        assert!(replacement(&[65], &[66], std::iter::once(0..1), &[]).is_err());
    }

    fn enter(source: &str) -> Option<String> {
        let mut units: Vec<_> = source.replace('\n', "\r").encode_utf16().collect();
        let change = list_enter(source, units.len())?;
        units.splice(change.replace, change.text);
        assert_eq!(change.select, units.len()..units.len());
        Some(String::from_utf16(&units).unwrap().replace('\r', "\n"))
    }

    #[test]
    fn continues_markdown_lists_with_checked_items_reset() {
        for (source, expected) in [
            ("- 甲😀", "- 甲😀\n- "),
            ("+ [X] 完成", "+ [X] 完成\n+ [ ] "),
            ("- [ ] 未完成", "- [ ] 未完成\n- [ ] "),
            ("009. 标题", "009. 标题\n010. "),
            ("9) 标题", "9) 标题\n10) "),
            ("> - 清单", "> - 清单\n> - "),
            ("- 上级\n  * 下级", "- 上级\n  * 下级\n  * "),
            ("- 完成\n- ", "- 完成\n"),
            ("> - [ ] ", "> "),
        ] {
            assert_eq!(enter(source).as_deref(), Some(expected), "{source}");
        }
    }

    #[test]
    fn ordinary_text_midline_and_code_keep_native_enter() {
        for source in [
            "普通文本",
            "-x",
            "---",
            "* * *",
            "~~~md\n- 例子",
            "    - 代码",
            "999999999. 末尾",
        ] {
            assert_eq!(enter(source), None, "{source}");
        }
        assert!(list_enter("- 内容", 3).is_none());
        let edit = list_enter("- 内容\n尾部", 4).unwrap();
        assert_eq!(edit.replace, 4..4);
        assert_eq!(edit.text, "\r- ".encode_utf16().collect::<Vec<_>>());
    }
}
