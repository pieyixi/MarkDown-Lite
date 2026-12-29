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
}
