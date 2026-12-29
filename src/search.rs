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
}
