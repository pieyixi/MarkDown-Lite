//! Lightweight JSON coloring for DirectWrite. Incomplete snippets are common
//! in documentation, so highlighting does not require a valid JSON document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Key,
    String,
    Number,
}

pub fn spans(text: &str) -> impl Iterator<Item = (Token, u32, u32)> + '_ {
    let mut chars = text.chars().peekable();
    let mut units = 0;
    std::iter::from_fn(move || {
        while let Some(c) = chars.next() {
            let start = units;
            units += c.len_utf16() as u32;
            let token = match c {
                '"' => {
                    let mut escaped = false;
                    for next in chars.by_ref() {
                        units += next.len_utf16() as u32;
                        if !escaped && next == '"' {
                            break;
                        }
                        escaped = !escaped && next == '\\';
                    }
                    let length = units - start;
                    while chars.peek().is_some_and(char::is_ascii_whitespace) {
                        chars.next();
                        units += 1;
                    }
                    let kind = if chars.peek() == Some(&':') {
                        Token::Key
                    } else {
                        Token::String
                    };
                    return Some((kind, start, length));
                }
                '0'..='9' | '-' if c != '-' || chars.peek().is_some_and(char::is_ascii_digit) => {
                    while chars
                        .next_if(|c| matches!(c, '0'..='9' | '.' | 'e' | 'E' | '+' | '-'))
                        .is_some()
                    {
                        units += 1;
                    }
                    Token::Number
                }
                _ => continue,
            };
            return Some((token, start, units - start));
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn colored(text: &str) -> Vec<(Token, String)> {
        let raw: Vec<_> = text.encode_utf16().collect();
        spans(text)
            .map(|(kind, start, len)| {
                (
                    kind,
                    String::from_utf16(&raw[start as usize..(start + len) as usize]).unwrap(),
                )
            })
            .collect()
    }
    #[test]
    fn colors_escaped_and_supplementary_characters_at_exact_utf16_offsets() {
        assert_eq!(
            colored(r#"{"😀" : "a\"2中", "n": -1.5e+2}"#),
            vec![
                (Token::Key, "\"😀\"".into()),
                (Token::String, r#""a\"2中""#.into()),
                (Token::Key, "\"n\"".into()),
                (Token::Number, "-1.5e+2".into())
            ]
        );
    }

    #[test]
    fn tolerates_truncated_and_non_json_examples() {
        assert_eq!(
            colored("中文😀 [12, - , \"end\\"),
            vec![
                (Token::Number, "12".into()),
                (Token::String, "\"end\\".into())
            ]
        );
        assert_eq!(spans("").count(), 0);
    }
}
