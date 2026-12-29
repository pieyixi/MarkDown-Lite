//! 只读取排版语义。不创建网页、不访问 src/href、不处理脚本或外部样式。
use super::*;

#[derive(Default)]
pub(super) struct Flow {
    containers: Vec<(String, CellAlignment)>,
}

fn attribute<'a>(mut attrs: &'a str, wanted: &str) -> Option<&'a str> {
    while !attrs.trim().is_empty() {
        attrs = attrs.trim_start();
        let i = attrs
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(attrs.len());
        let key = &attrs[..i];
        attrs = attrs[i..].trim_start();
        let Some(rest) = attrs.strip_prefix('=') else {
            continue;
        };
        attrs = rest.trim_start();
        let value = if let Some(q @ ('\'' | '"')) = attrs.chars().next() {
            let (v, tail) = attrs[1..].split_once(q)?;
            attrs = tail;
            v
        } else {
            let i = attrs.find(char::is_whitespace).unwrap_or(attrs.len());
            let v = &attrs[..i];
            attrs = &attrs[i..];
            v
        };
        if key.eq_ignore_ascii_case(wanted) {
            return Some(value);
        }
    }
    None
}

fn align(attrs: &str) -> Option<CellAlignment> {
    let value = attribute(attrs, "align").or_else(|| {
        attribute(attrs, "style")?.split(';').find_map(|pair| {
            let (key, value) = pair.split_once(':')?;
            key.trim()
                .eq_ignore_ascii_case("text-align")
                .then_some(value.trim())
        })
    })?;
    match value.trim().to_ascii_lowercase().as_str() {
        "center" => Some(CellAlignment::Center),
        "right" => Some(CellAlignment::Right),
        "left" => Some(CellAlignment::Left),
        _ => None,
    }
}

fn split_tag(tag: &str) -> (bool, String, &str) {
    let body = tag[1..tag.len() - 1].trim().trim_end_matches('/');
    let closing = body.starts_with('/');
    let body = body.trim_start_matches('/');
    let (key, attrs) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
    (closing, key.to_ascii_lowercase(), attrs)
}

fn tag_end(input: &str) -> Option<usize> {
    if input.starts_with("<!--") {
        return input.find("-->").map(|p| p + 3);
    }
    let mut quote = None;
    for (i, b) in input.bytes().enumerate().skip(1) {
        if let Some(q) = quote {
            if b == q {
                quote = None
            }
        } else if matches!(b, b'\'' | b'"') {
            quote = Some(b)
        } else if b == b'>' {
            return Some(i + 1);
        } else if b == b'<' {
            return None;
        }
    }
    None
}

impl Flow {
    pub(super) fn alignment(&self) -> CellAlignment {
        self.containers.last().map(|c| c.1).unwrap_or_default()
    }

    pub(super) fn inline(&self, tag: &str, p: &mut Pending) {
        if tag.starts_with("<!--") {
            return;
        }
        if !tag.starts_with('<') || !tag.ends_with('>') {
            p.push(tag);
            return;
        }
        let (close, name, attrs) = split_tag(tag);
        let style = match name.as_str() {
            "b" | "strong" => InlineStyleKind::Strong,
            "i" | "em" => InlineStyleKind::Emphasis,
            "del" | "s" | "strike" => InlineStyleKind::Strikethrough,
            "u" | "ins" => InlineStyleKind::Underline,
            "mark" => InlineStyleKind::Highlight,
            "code" | "kbd" | "samp" => InlineStyleKind::Code,
            "br" => {
                if !close {
                    p.push("\n");
                }
                return;
            }
            "img" => {
                if let Some(alt) = attribute(attrs, "alt").filter(|s| !s.is_empty()) {
                    if !p.text.is_empty() && !p.text.ends_with(char::is_whitespace) {
                        p.push(" ");
                    }
                    p.push(alt);
                }
                return;
            }
            "a" => {
                if close {
                    p.finish_link()
                } else if let Some(url) = attribute(attrs, "href") {
                    p.begin_link(url.into())
                }
                return;
            }
            "center" | "span" | "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if !close && !matches!(p.kind, Some(BlockKind::TableRow(_))) {
                    if name == "center" {
                        p.alignment = CellAlignment::Center;
                    } else if let Some(a) = align(attrs) {
                        p.alignment = a;
                    }
                }
                return;
            }
            _ => {
                p.push(tag);
                return;
            }
        };
        if close {
            p.finish_style(style)
        } else {
            p.begin_style(style)
        }
    }

    // 块内只还原文字格式，保留无法识别的内容，不将图片或链接转成加载请求。
    fn raw_text(value: &str, p: &mut Pending) {
        let body = value.trim();
        if !body.contains(['*', '_', '&', '`', '~'])
            || p.active_styles.iter().any(|s| s.0 == InlineStyleKind::Code)
        {
            p.push(value);
            return;
        }
        let events: Vec<_> = Parser::new_ext(body, Options::ENABLE_STRIKETHROUGH).collect();
        if !events.iter().all(|event| {
            matches!(
                event,
                Event::Text(_)
                    | Event::Code(_)
                    | Event::Start(
                        Tag::Paragraph | Tag::Strong | Tag::Emphasis | Tag::Strikethrough
                    )
                    | Event::End(
                        TagEnd::Paragraph
                            | TagEnd::Strong
                            | TagEnd::Emphasis
                            | TagEnd::Strikethrough
                    )
            )
        }) {
            p.push(value);
            return;
        }
        p.push(&value[..value.len() - value.trim_start().len()]);
        for event in events {
            match event {
                Event::Text(t) => p.push(&t),
                Event::Code(t) => {
                    p.begin_style(InlineStyleKind::Code);
                    p.push(&t);
                    p.finish_style(InlineStyleKind::Code);
                }
                Event::Start(Tag::Strong) => p.begin_style(InlineStyleKind::Strong),
                Event::End(TagEnd::Strong) => p.finish_style(InlineStyleKind::Strong),
                Event::Start(Tag::Emphasis) => p.begin_style(InlineStyleKind::Emphasis),
                Event::End(TagEnd::Emphasis) => p.finish_style(InlineStyleKind::Emphasis),
                Event::Start(Tag::Strikethrough) => p.begin_style(InlineStyleKind::Strikethrough),
                Event::End(TagEnd::Strikethrough) => p.finish_style(InlineStyleKind::Strikethrough),
                _ => {}
            }
        }
        p.push(&value[value.trim_end().len()..]);
    }

    // CommonMark 将块级 HTML 整行交给调用者，可能一行有多个容器和标题。
    pub(super) fn raw(
        &mut self,
        line: &str,
        source_line: usize,
        p: &mut Pending,
        out: &mut Vec<Block>,
    ) {
        let mut line = line.trim_end_matches(['\r', '\n']);
        let at_start = line.trim_start();
        let hashes = at_start.bytes().take_while(|c| *c == b'#').count();
        if (1..=6).contains(&hashes) && at_start[hashes..].starts_with(' ') {
            p.finish(out);
            p.source_line = source_line;
            p.begin(BlockKind::Heading(hashes as u8));
            p.alignment = self.alignment();
            line = at_start[hashes..].trim_start();
        } else if !p.text.is_empty()
            && !line.is_empty()
            && !line.starts_with('<')
            && !p.text.ends_with('\n')
        {
            p.push(" ");
        }
        while !line.is_empty() {
            if line.starts_with('<')
                && let Some(end) = tag_end(line)
            {
                let tag = &line[..end];
                line = &line[end..];
                if tag.starts_with("<!--") {
                    continue;
                }
                let (close, name, attrs) = split_tag(tag);
                match name.as_str() {
                    "center" | "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        p.finish(out);
                        p.source_line = source_line;
                        if close {
                            if let Some(index) =
                                self.containers.iter().rposition(|(n, _)| *n == name)
                            {
                                self.containers.truncate(index);
                            }
                        } else {
                            let alignment = if name == "center" {
                                CellAlignment::Center
                            } else {
                                align(attrs).unwrap_or(self.alignment())
                            };
                            if let Some(level) = name.strip_prefix('h') {
                                p.begin(BlockKind::Heading(level.as_bytes()[0] - b'0'));
                            }
                            p.alignment = alignment;
                            self.containers.push((name, alignment));
                        }
                    }
                    "hr" => {
                        p.finish(out);
                        p.source_line = source_line;
                        out.push(Block {
                            source_line,
                            ..Block::new(BlockKind::Rule, "")
                        });
                    }
                    _ => {
                        p.begin(BlockKind::Paragraph);
                        p.alignment = self.alignment();
                        self.inline(tag, p);
                    }
                }
            } else {
                let start = line.chars().next().unwrap().len_utf8();
                let end = line[start..].find('<').map_or(line.len(), |i| i + start);
                let value = &line[..end];
                line = &line[end..];
                if value.trim().is_empty() && p.text.is_empty() {
                    continue;
                }
                let value = if p.text.is_empty() {
                    value.trim_start()
                } else {
                    value
                };
                let value = value.trim_end_matches(['\r', '\n']);
                if value.is_empty() {
                    continue;
                }
                p.begin(BlockKind::Paragraph);
                p.alignment = self.alignment();
                if p.text.is_empty() && !self.containers.is_empty() {
                    let hashes = value.bytes().take_while(|c| *c == b'#').count();
                    if (1..=6).contains(&hashes) && value[hashes..].starts_with(' ') {
                        p.kind = Some(BlockKind::Heading(hashes as u8));
                        Self::raw_text(value[hashes..].trim_start(), p);
                        continue;
                    }
                }
                Self::raw_text(value, p);
            }
        }
        if matches!(p.kind, Some(BlockKind::Heading(_)))
            && !self
                .containers
                .iter()
                .any(|(name, _)| name.starts_with('h'))
        {
            p.finish(out);
            p.source_line = source_line;
        }
    }
}
