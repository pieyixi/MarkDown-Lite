//! Search offsets must address the original DirectWrite text, even when
//! lowercasing expands one source character into multiple code points.
use crate::markdown::Block;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Hit {
    pub block: usize,
    pub start: u32,
    pub length: u32,
}

pub fn find(blocks: &[Block], query: &str) -> Vec<Hit> {
    let mut hits = Vec::new();
    if !query.is_empty() {
        let query = query.to_lowercase();
        for (index, block) in blocks.iter().enumerate() {
            find_in(&mut hits, index, &block.text, &query);
        }
    }
    hits
}

fn find_in(hits: &mut Vec<Hit>, block: usize, value: &str, query: &str) {
    let lower = value.to_lowercase();
    let mut chars = value.chars();
    let (mut byte, mut unit) = (0, 0);
    // Walk the two coordinate spaces once. Contextual final sigma has the
    // same UTF-8 width as sigma. An inner hit on İ covers the entire scalar.
    for (index, term) in lower.match_indices(query) {
        let mut start = unit;
        while byte < index + term.len() {
            let Some(c) = chars.next() else { return };
            if byte <= index {
                start = unit;
            }
            byte += c.to_lowercase().map(char::len_utf8).sum::<usize>();
            unit += c.len_utf16() as u32;
        }
        hits.push(Hit {
            block,
            start,
            length: unit - start,
        });
    }
}

/// Hits are ordered first by block, then by source offset.
pub fn in_span(hits: &[Hit], block: usize, offset: u32, length: u32) -> &[Hit] {
    let begin = hits.partition_point(|h| (h.block, h.start) < (block, offset));
    let rest = &hits[begin..];
    let end = rest.partition_point(|h| h.block == block && h.start < offset.saturating_add(length));
    &rest[..end]
}

/// Keep the search field single-line and bounded even after Ctrl+A.
pub fn selected(value: &str, start: u32, end: u32) -> Option<String> {
    let len = end.checked_sub(start)?;
    if !(1..=256).contains(&len) {
        return None;
    }
    let units: Vec<_> = value
        .encode_utf16()
        .skip(start as usize)
        .take(len as usize)
        .collect();
    if units.len() != len as usize {
        return None;
    }
    let text = String::from_utf16(&units).ok()?;
    (!text.trim().is_empty() && !text.chars().any(char::is_control)).then_some(text)
}

pub fn selected_hit(
    hits: &[Hit],
    blocks: &[Block],
    offsets: &[u32],
    position: u32,
) -> Option<usize> {
    let index = offsets.partition_point(|&p| p <= position).checked_sub(1)?;
    let block = blocks.get(index)?;
    let prefix = block
        .list_marker
        .as_ref()
        .map_or(0, |m| m.encode_utf16().count() as u32 + 2);
    let local = (position - offsets[index]).checked_sub(prefix)?;
    hits.binary_search_by_key(&(index, local), |h| (h.block, h.start))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::parse;

    #[test]
    fn source_offsets_survive_expanding_case_and_surrogates() {
        let blocks = parse("İ😀x İX");
        let ranges = |q| {
            find(&blocks, q)
                .into_iter()
                .map(|h| (h.start, h.length))
                .collect::<Vec<_>>()
        };
        assert_eq!(ranges("x"), vec![(3, 1), (6, 1)]);
        assert_eq!(ranges("i\u{307}"), vec![(0, 1), (5, 1)]);
        assert_eq!(ranges("İ😀"), vec![(0, 3)]);
        assert_eq!(ranges("i"), vec![(0, 1), (5, 1)]);
        assert_eq!(ranges("\u{307}x"), vec![(5, 2)]);
        assert!(ranges("").is_empty());
    }

    #[test]
    fn table_cells_and_adjacent_blocks_get_only_their_own_hits() {
        let hits = find(&parse("x\n\n| x | x |\n|---|---|\n| x | x |\n\nx"), "X");
        assert_eq!(hits.len(), 6);
        assert_eq!(
            in_span(&hits, 1, 2, 1),
            &[Hit {
                block: 1,
                start: 2,
                length: 1
            }]
        );
        assert_eq!(in_span(&hits, 2, 0, 3), &hits[3..5]);
        assert!(in_span(&hits, 2, 1, 1).is_empty());
        assert!(in_span(&hits, 99, 0, 1).is_empty());
    }
    #[test]
    fn search_ranges_point_to_exact_terms_in_utf16() {
        let case_insensitive_utf16_ranges = |text, query| {
            find(&parse(text), query)
                .into_iter()
                .map(|h| (h.start, h.length))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            case_insensitive_utf16_ranges("奶子和奶子", "奶子"),
            vec![(0, 2), (3, 2)]
        );
        assert_eq!(
            case_insensitive_utf16_ranges("A😀a", "a"),
            vec![(0, 1), (3, 1)]
        );
        assert!(case_insensitive_utf16_ranges("正文", "").is_empty());
    }

    #[test]
    fn selected_seed_skips_multiline_whitespace_and_partial_surrogates() {
        assert_eq!(selected("😀中文", 2, 4).as_deref(), Some("中文"));
        assert_eq!(selected("😀中文", 1, 4), None);
        assert_eq!(selected("x\ny", 0, 3), None);
        assert_eq!(selected("  ", 0, 2), None);
        assert_eq!(selected(&"A".repeat(257), 0, 257), None);
    }
    #[test]
    fn selected_occurrence_accounts_for_list_marker() {
        let blocks = parse("甲\n\n- 甲😀甲");
        let hits = find(&blocks, "甲");
        let marker = blocks[1]
            .list_marker
            .as_ref()
            .unwrap()
            .encode_utf16()
            .count() as u32
            + 2;
        assert_eq!(
            selected_hit(&hits, &blocks, &[0, 3], 3 + marker + 3),
            Some(2)
        );
        assert_eq!(selected_hit(&hits, &blocks, &[0, 3], 3), None);
    }
}
