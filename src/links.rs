//! Resolve Markdown destinations inside the reader, without shell dispatch.
use crate::markdown::{Block, BlockKind};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub enum Destination {
    Document {
        path: Option<PathBuf>,
        fragment: Option<String>,
    },
    Web,
}

fn decode(value: &str) -> Option<String> {
    let mut bytes = value.bytes();
    let mut output = Vec::with_capacity(value.len());
    while let Some(b) = bytes.next() {
        let b = if b == b'%' {
            let hi = (bytes.next()? as char).to_digit(16)?;
            let lo = (bytes.next()? as char).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else {
            b
        };
        output.push(b);
    }
    let text = String::from_utf8(output).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

pub fn local_image(document: &Path, source: &str) -> Option<PathBuf> {
    let decoded = decode(source)?;
    let name = decoded.replace('\\', "/");
    if name.starts_with("//") || name.contains("://") {
        return None;
    }
    let candidate = PathBuf::from(name);
    if candidate.is_absolute() {
        Some(candidate)
    } else {
        Some(document.parent()?.join(candidate))
    }
}

pub fn resolve(current: &Path, target: &str) -> Option<Destination> {
    if target.is_empty() || target.chars().any(char::is_control) {
        return None;
    }
    if let Some((scheme, _)) = target.split_once("://")
        && (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
    {
        return Some(Destination::Web);
    }
    let (name, fragment) = match target.split_once('#') {
        Some((name, f)) => (name, Some(decode(f)?)),
        None => (target, None),
    };
    let path = if name.is_empty() {
        None
    } else {
        let name = decode(name)?.replace('\\', "/");
        // No UNC paths, drive prefixes, streams or non-document handlers.
        if name.starts_with('/') || name.contains([':', '?', '*', '"', '|', '<', '>']) {
            return None;
        }
        let relative = Path::new(&name);
        let ext = relative.extension()?.to_str()?.to_ascii_lowercase();
        if !matches!(ext.as_str(), "md" | "markdown" | "mdown" | "mkd") {
            return None;
        }
        Some(current.parent()?.join(relative))
    };
    Some(Destination::Document { path, fragment })
}

fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| {
            if c.is_whitespace() {
                Some('-')
            } else if c.is_alphanumeric() || matches!(c, '_' | '-') {
                Some(c)
            } else {
                None
            }
        })
        .collect()
}

pub fn heading(blocks: &[Block], fragment: &str) -> Option<usize> {
    if fragment.is_empty() {
        return (!blocks.is_empty()).then_some(0);
    }
    let wanted = slug(fragment);
    let mut used = HashSet::new();
    let mut suffixes = HashMap::new();
    for (index, block) in blocks.iter().enumerate() {
        if !matches!(block.kind, BlockKind::Heading(_)) {
            continue;
        }
        let base = slug(&block.text);
        let mut id = base.clone();
        while used.contains(&id) {
            let n = suffixes.entry(base.clone()).or_insert(0usize);
            *n += 1;
            id = format!("{base}-{n}");
        }
        if (!wanted.is_empty() && wanted == id) || fragment == block.text {
            return Some(index);
        }
        used.insert(id);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::parse;

    #[test]
    fn markdown_links_resolve_against_document_and_decode_once() {
        let doc = Path::new("docs/README.md");
        let text = parse("[说明](guide%20a.MD#%E4%B8%AD%E6%96%87)");
        assert_eq!(
            resolve(doc, &text[0].links[0].target),
            Some(Destination::Document {
                path: Some(PathBuf::from("docs/guide a.MD")),
                fragment: Some("中文".into())
            })
        );
        assert_eq!(
            resolve(doc, "a%23b.md#100%25"),
            Some(Destination::Document {
                path: Some(PathBuf::from("docs/a#b.md")),
                fragment: Some("100%".into())
            })
        );
        assert_eq!(
            resolve(Path::new(""), "#"),
            Some(Destination::Document {
                path: None,
                fragment: Some(String::new())
            })
        );
        assert_eq!(resolve(doc, "https://example.org"), Some(Destination::Web));
    }

    #[test]
    fn invalid_or_non_document_destinations_are_not_opened() {
        for s in [
            "",
            "cmd.exe",
            "file:///a.md",
            "//host/x.md",
            "%5c%5chost/x.md",
            "D:/x.md",
            "x.md:other.md",
            "x.md%00.md",
            "%fd.md",
            "x.md#%2",
            "ftp://test/x.md",
        ] {
            assert_eq!(resolve(Path::new("README.md"), s), None, "{s}");
        }
    }

    #[test]
    fn heading_links_include_folded_children_and_disambiguate_duplicates() {
        let b = parse(
            "# 中文 **标题**！\n\n## Hello, World!\n\n## Hello World\n\n## Hello World-1\n\n## Hello World",
        );
        assert_eq!(heading(&b, "中文-标题"), Some(0));
        assert_eq!(heading(&b, "hello-world"), Some(1));
        assert_eq!(heading(&b, "Hello World-1"), Some(2));
        assert_eq!(heading(&b, "hello-world-1-1"), Some(3));
        assert_eq!(heading(&b, "hello-world-2"), Some(4));
        assert_eq!(heading(&b, "missing"), None);
    }

    #[test]
    fn local_images_decode_spaces_and_do_not_resolve_unc_or_web_paths() {
        let doc = Path::new("docs/file.md");
        assert_eq!(
            local_image(doc, "images/图%20一.png"),
            Some(PathBuf::from("docs/images/图 一.png"))
        );
        for name in [
            "%2F%2Fhost/x.png",
            r"\\host\a.png",
            "https://example.org/a.jpg",
            "%00",
        ] {
            assert!(local_image(doc, name).is_none());
        }
    }
}
