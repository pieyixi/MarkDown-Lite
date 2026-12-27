use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::math;
mod markup;

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Heading(u8),
    Paragraph,
    Quote,
    Bullet,
    Code(Option<String>),
    Image(String),
    TableRow(bool),
    Math,
    Rule,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InlineStyleKind {
    Strong,
    Emphasis,
    Strikethrough,
    Underline,
    Highlight,
    Code,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CellAlignment {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StyleSpan {
    pub start_utf16: u32,
    pub length_utf16: u32,
    pub kind: InlineStyleKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkSpan {
    pub start_utf16: u32,
    pub length_utf16: u32,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub source_line: usize,
    pub kind: BlockKind,
    pub text: String,
    pub links: Vec<LinkSpan>,
    pub styles: Vec<StyleSpan>,
    pub table_alignments: Vec<CellAlignment>,
    pub list_marker: Option<String>,
    pub math_source: Option<String>,
    pub alignment: CellAlignment,
    pub depth: u8,
}

fn normalize_math_delimiters(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut fenced = false;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            output.push_str(line);
            continue;
        }
        if fenced {
            output.push_str(line);
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut index = 0;
        let mut code_ticks = 0_usize;
        while index < chars.len() {
            if chars[index] == '`' {
                let start = index;
                while index < chars.len() && chars[index] == '`' {
                    index += 1;
                }
                let count = index - start;
                code_ticks = if code_ticks == 0 {
                    count
                } else if code_ticks == count {
                    0
                } else {
                    code_ticks
                };
                output.extend(chars[start..index].iter());
                continue;
            }
            if code_ticks == 0 && chars[index] == '\\' && index + 1 < chars.len() {
                match chars[index + 1] {
                    '(' | ')' => {
                        output.push('$');
                        index += 2;
                        continue;
                    }
                    '[' | ']' => {
                        output.push_str("$$");
                        index += 2;
                        continue;
                    }
                    _ => {}
                }
            }
            output.push(chars[index]);
            index += 1;
        }
    }
    output
}

const MATH_BLOCK_PREFIX: &str = "MDMATHBLOCK";
const MATH_BLOCK_SUFFIX: &str = "X";

fn math_block_token(index: usize) -> String {
    format!("{MATH_BLOCK_PREFIX}{index:08}{MATH_BLOCK_SUFFIX}")
}

fn token_index(value: &str, count: usize) -> Option<usize> {
    let value = value.trim();
    let digits = value
        .strip_prefix(MATH_BLOCK_PREFIX)?
        .strip_suffix(MATH_BLOCK_SUFFIX)?;
    if digits.len() != 8 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let index = digits.parse::<usize>().ok()?;
    (index < count).then_some(index)
}

fn find_display_opener(line: &str, start: usize) -> Option<(usize, &'static str, &'static str)> {
    let bytes = line.as_bytes();
    let mut index = start;
    let mut code_ticks = 0_usize;
    while index < bytes.len() {
        if bytes[index] == b'`' {
            let run_start = index;
            while index < bytes.len() && bytes[index] == b'`' {
                index += 1;
            }
            let count = index - run_start;
            code_ticks = if code_ticks == 0 {
                count
            } else if code_ticks == count {
                0
            } else {
                code_ticks
            };
            continue;
        }
        if code_ticks == 0 {
            if bytes[index..].starts_with(b"\\[") {
                return Some((index, "\\[", "\\]"));
            }
            if bytes[index..].starts_with(b"$$") && (index == 0 || bytes[index - 1] != b'\\') {
                return Some((index, "$$", "$$"));
            }
        }
        index += 1;
    }
    None
}

/// Extract display math before pulldown-cmark sees it.  Formula bodies can
/// legally begin with `+`, `-`, `*`, contain underscores, or span paragraphs;
/// feeding those bytes to Markdown first corrupts the formula into lists and
/// emphasis.  An isolated alphanumeric placeholder survives Markdown parsing
/// unchanged and is restored as a dedicated math block below.
fn protect_display_math(source: &str) -> (String, Vec<String>, Vec<(usize, usize)>) {
    let mut protected = String::with_capacity(source.len());
    // Only display replacements change the number of lines. Keep the source
    // offsets at either boundary, not a second copy of every input line.
    let mut boundaries = Vec::new();
    let mut formulas = Vec::new();
    let mut rest = source;
    let mut fenced = false;

    while !rest.is_empty() {
        let line_end = rest.find('\n').map_or(rest.len(), |index| index + 1);
        let line = &rest[..line_end];
        let line_start = source.len() - rest.len();
        rest = &rest[line_end..];
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            protected.push_str(line);
            continue;
        }
        if fenced {
            protected.push_str(line);
            continue;
        }

        let mut cursor = 0;
        while cursor < line.len() {
            let Some((start, open, close)) = find_display_opener(line, cursor) else {
                protected.push_str(&line[cursor..]);
                break;
            };
            protected.push_str(&line[cursor..start]);
            let after_open = start + open.len();
            let mut formula = String::new();

            if let Some(relative_close) = line[after_open..].find(close) {
                let end = after_open + relative_close;
                formula.push_str(&line[after_open..end]);
                let index = formulas.len();
                formulas.push(formula.trim().to_owned());
                boundaries.push((protected.len(), line_start + start));
                protected.push_str("\n\n");
                protected.push_str(&math_block_token(index));
                protected.push_str("\n\n");
                boundaries.push((protected.len(), line_start + end + close.len()));
                cursor = end + close.len();
                continue;
            }

            formula.push_str(&line[after_open..]);
            loop {
                if rest.is_empty() {
                    // 未闭合公式不能吃掉文件余下的正文。
                    protected.push_str(open);
                    protected.push_str(&formula);
                    break;
                }
                let next_end = rest.find('\n').map_or(rest.len(), |index| index + 1);
                let next = &rest[..next_end];
                rest = &rest[next_end..];
                if let Some(end) = next.find(close) {
                    formula.push_str(&next[..end]);
                    let suffix = &next[end + close.len()..];
                    let index = formulas.len();
                    formulas.push(formula.trim().to_owned());
                    boundaries.push((protected.len(), line_start + start));
                    protected.push_str("\n\n");
                    protected.push_str(&math_block_token(index));
                    protected.push_str("\n\n");
                    boundaries.push((protected.len(), source.len() - rest.len() - suffix.len()));
                    protected.push_str(suffix);
                    break;
                }
                formula.push_str(next);
            }
            cursor = line.len();
        }
    }
    (protected, formulas, boundaries)
}

impl Block {
    fn new(kind: BlockKind, text: impl Into<String>) -> Self {
        Self {
            source_line: 0,
            kind,
            text: text.into(),
            links: Vec::new(),
            styles: Vec::new(),
            table_alignments: Vec::new(),
            list_marker: None,
            math_source: None,
            alignment: CellAlignment::Left,
            depth: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Pending {
    source_line: usize,
    alignment: CellAlignment,
    depth: u8,
    units: u32,
    kind: Option<BlockKind>,
    text: String,
    links: Vec<LinkSpan>,
    active_link: Option<(u32, String)>,
    styles: Vec<StyleSpan>,
    active_styles: Vec<(InlineStyleKind, u32)>,
    table_alignments: Vec<CellAlignment>,
    list_marker: Option<String>,
}

impl Pending {
    fn begin(&mut self, kind: BlockKind) {
        if self.kind.is_none() {
            self.kind = Some(kind);
            self.text.clear();
            self.units = 0;
            self.links.clear();
            self.active_link = None;
            self.styles.clear();
            self.active_styles.clear();
            self.table_alignments.clear();
            self.list_marker = None;
        }
    }

    fn push(&mut self, value: &str) {
        self.text.push_str(value);
        self.units += value.encode_utf16().count() as u32;
    }

    fn begin_link(&mut self, target: String) {
        self.active_link = Some((self.units, target));
    }

    fn finish_link(&mut self) {
        if let Some((start_utf16, target)) = self.active_link.take() {
            let end_utf16 = self.units;
            if end_utf16 > start_utf16 {
                self.links.push(LinkSpan {
                    start_utf16,
                    length_utf16: end_utf16 - start_utf16,
                    target,
                });
            }
        }
    }

    fn begin_style(&mut self, kind: InlineStyleKind) {
        self.active_styles.push((kind, self.units));
    }

    fn finish_style(&mut self, kind: InlineStyleKind) {
        if let Some(index) = self
            .active_styles
            .iter()
            .rposition(|(active, _)| *active == kind)
        {
            let (_, start_utf16) = self.active_styles.remove(index);
            let end_utf16 = self.units;
            if end_utf16 > start_utf16 {
                self.styles.push(StyleSpan {
                    start_utf16,
                    length_utf16: end_utf16 - start_utf16,
                    kind,
                });
            }
        }
    }

    fn finish(&mut self, output: &mut Vec<Block>) {
        let Some(kind) = self.kind.take() else {
            return;
        };
        let mut text = std::mem::take(&mut self.text);
        let end = if matches!(kind, BlockKind::Code(_)) {
            text.strip_suffix('\n').unwrap_or(&text).len()
        } else {
            text.trim_end().len()
        };
        text.truncate(end);
        self.units = 0;
        if !text.is_empty() || matches!(kind, BlockKind::Rule) {
            output.push(Block {
                source_line: self.source_line,
                kind,
                text,
                links: std::mem::take(&mut self.links),
                styles: std::mem::take(&mut self.styles),
                table_alignments: std::mem::take(&mut self.table_alignments),
                list_marker: self.list_marker.take(),
                math_source: None,
                alignment: self.alignment,
                depth: self.depth,
            });
        }
        self.alignment = CellAlignment::Left;
        self.depth = 0;
    }
}

fn heading_number(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// 预览、目录和复制共用这份显示列表，编辑器始终保留原文。
pub fn parse(source: &str) -> Vec<Block> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_GFM);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_MATH);

    let mut blocks = Vec::new();
    let mut pending = Pending::default();
    let mut html = markup::Flow::default();
    let mut footnote = None;
    let mut quote_depth = 0_u8;
    let mut item_depth = 0_u8;
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut current_item_marker: Option<String> = None;
    let mut table_row = false;
    let mut table_head = false;
    let mut table_alignments = Vec::new();
    let mut pending_image: Option<(String, String)> = None;

    let (protected, display_math, boundaries) = protect_display_math(source);
    let normalized = normalize_math_delimiters(&protected);
    let mut shifts = Vec::new();
    let (mut a, mut b, mut original, mut mapped) = (0, 0, 0, 0);
    for (next_a, next_b) in boundaries {
        mapped += protected[a..next_a].bytes().filter(|c| *c == 10).count();
        original += source[b..next_b].bytes().filter(|c| *c == 10).count();
        shifts.push((mapped, original));
        a = next_a;
        b = next_b;
    }
    let (mut cursor, mut line) = (0, 0);
    for (event, range) in Parser::new_ext(&normalized, options).into_offset_iter() {
        // End tags may point back to the start of a container.
        if range.start > cursor {
            line += normalized.as_bytes()[cursor..range.start]
                .iter()
                .filter(|c| **c == 10)
                .count();
            cursor = range.start;
        }
        let source_line = shifts
            .partition_point(|&(at, _)| at <= line)
            .checked_sub(1)
            .map_or(line, |i| {
                let (at, start) = shifts[i];
                if i % 2 == 0 { start } else { start + line - at }
            });
        let starts_block = matches!(
            event,
            Event::Start(
                Tag::Item
                    | Tag::Paragraph
                    | Tag::Heading { .. }
                    | Tag::CodeBlock(_)
                    | Tag::TableHead
                    | Tag::TableRow
            )
        );
        if pending.kind.is_none() {
            pending.source_line = source_line;
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                pending.finish(&mut blocks);
                pending.begin(BlockKind::Heading(heading_number(level)));
                pending.alignment = html.alignment();
            }
            Event::Start(Tag::Paragraph) => {
                let first = pending.text.is_empty() && pending.list_marker.is_some();
                pending.finish(&mut blocks);
                let kind = if item_depth > 0 {
                    BlockKind::Bullet
                } else if quote_depth > 0 {
                    BlockKind::Quote
                } else {
                    BlockKind::Paragraph
                };
                pending.begin(kind);
                pending.alignment = html.alignment();
                if item_depth > 0 {
                    pending.depth = item_depth - 1;
                    if first {
                        pending.list_marker.clone_from(&current_item_marker);
                    }
                } else if let Some(label) = footnote.take() {
                    pending.push(&format!("[{label}]  "));
                }
            }
            Event::Start(Tag::List(start)) => list_stack.push(start),
            Event::Start(Tag::BlockQuote(_)) => quote_depth = quote_depth.saturating_add(1),
            Event::Start(Tag::Item) => {
                pending.finish(&mut blocks);
                item_depth = item_depth.saturating_add(1);
                pending.begin(BlockKind::Bullet);
                pending.depth = item_depth - 1;
                current_item_marker = match list_stack.last_mut() {
                    Some(Some(next)) => {
                        let marker = format!("{}.", *next);
                        *next += 1;
                        Some(marker)
                    }
                    _ => Some("•".into()),
                };
                pending.list_marker.clone_from(&current_item_marker);
            }
            Event::Start(Tag::HtmlBlock) => {
                pending.finish(&mut blocks);
            }
            Event::Start(Tag::FootnoteDefinition(label)) => footnote = Some(label.into_string()),
            Event::End(TagEnd::FootnoteDefinition) => footnote = None,
            Event::FootnoteReference(label) => pending.push(&format!("[{label}]")),
            Event::Start(Tag::CodeBlock(kind)) => {
                pending.finish(&mut blocks);
                let language = match kind {
                    CodeBlockKind::Fenced(value) if !value.is_empty() => Some(value.into_string()),
                    _ => None,
                };
                pending.begin(BlockKind::Code(language));
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                pending.begin_link(dest_url.into_string());
            }
            Event::Start(Tag::Strong) => pending.begin_style(InlineStyleKind::Strong),
            Event::Start(Tag::Emphasis) => pending.begin_style(InlineStyleKind::Emphasis),
            Event::Start(Tag::Strikethrough) => {
                pending.begin_style(InlineStyleKind::Strikethrough);
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                if !table_row {
                    pending.finish(&mut blocks);
                }
                pending_image = Some((dest_url.into_string(), String::new()));
            }
            Event::Start(Tag::Table(alignments)) => {
                table_alignments = alignments
                    .into_iter()
                    .map(|alignment| match alignment {
                        Alignment::None | Alignment::Left => CellAlignment::Left,
                        Alignment::Center => CellAlignment::Center,
                        Alignment::Right => CellAlignment::Right,
                    })
                    .collect();
            }
            Event::Start(Tag::TableRow) => {
                pending.finish(&mut blocks);
                pending.begin(BlockKind::TableRow(table_head));
                pending.table_alignments.clone_from(&table_alignments);
                table_row = true;
            }
            Event::Start(Tag::TableHead) => {
                pending.finish(&mut blocks);
                table_head = true;
                table_row = true;
                pending.begin(BlockKind::TableRow(true));
                pending.table_alignments.clone_from(&table_alignments);
            }
            Event::Start(Tag::TableCell) => {}
            Event::End(TagEnd::Heading(_))
            | Event::End(TagEnd::Paragraph)
            | Event::End(TagEnd::CodeBlock)
            | Event::End(TagEnd::HtmlBlock) => pending.finish(&mut blocks),
            Event::End(TagEnd::BlockQuote(_)) => quote_depth = quote_depth.saturating_sub(1),
            Event::End(TagEnd::Item) => {
                pending.finish(&mut blocks);
                item_depth = item_depth.saturating_sub(1);
                current_item_marker = None;
            }
            Event::End(TagEnd::List(_)) => {
                list_stack.pop();
            }
            Event::End(TagEnd::TableRow) => {
                pending.finish(&mut blocks);
                table_row = false;
            }
            Event::End(TagEnd::TableHead) => {
                pending.finish(&mut blocks);
                table_head = false;
                table_row = false;
            }
            Event::End(TagEnd::Table) => table_alignments.clear(),
            Event::End(TagEnd::TableCell) => {
                if table_row {
                    pending.push("\u{1f}");
                }
            }
            Event::End(TagEnd::Link) => pending.finish_link(),
            Event::End(TagEnd::Strong) => pending.finish_style(InlineStyleKind::Strong),
            Event::End(TagEnd::Emphasis) => pending.finish_style(InlineStyleKind::Emphasis),
            Event::End(TagEnd::Strikethrough) => {
                pending.finish_style(InlineStyleKind::Strikethrough);
            }
            Event::End(TagEnd::Image) => {
                if let Some((source, alt)) = pending_image.take() {
                    if table_row {
                        pending.push(if alt.is_empty() { "图片" } else { &alt });
                        continue;
                    }
                    let mut image = Block::new(BlockKind::Image(source), alt);
                    image.source_line = source_line;
                    blocks.push(image);
                    pending.source_line = source_line;
                    pending.begin(if item_depth > 0 {
                        BlockKind::Bullet
                    } else if quote_depth > 0 {
                        BlockKind::Quote
                    } else {
                        BlockKind::Paragraph
                    });
                }
            }
            Event::Text(value) => {
                if let Some((_, alt)) = pending_image.as_mut() {
                    alt.push_str(&value);
                } else if let Some(index) = token_index(&value, display_math.len()) {
                    pending.finish(&mut blocks);
                    let source = display_math[index].clone();
                    let mut block = Block::new(BlockKind::Math, math::inline_text(&source));
                    block.math_source = Some(source);
                    block.source_line = source_line;
                    blocks.push(block);
                } else {
                    pending.push(&value);
                }
            }
            Event::Code(value) => {
                if let Some((_, alt)) = pending_image.as_mut() {
                    alt.push_str(&value);
                } else {
                    pending.begin_style(InlineStyleKind::Code);
                    pending.push(&value);
                    pending.finish_style(InlineStyleKind::Code);
                }
            }
            Event::InlineMath(value) => {
                pending.push(&math::inline_text(&value));
            }
            Event::DisplayMath(value) => {
                pending.finish(&mut blocks);
                let source = value.into_string();
                let mut block = Block::new(BlockKind::Math, math::inline_text(&source));
                block.math_source = Some(source);
                block.source_line = source_line;
                blocks.push(block);
            }
            Event::Html(value) => html.raw(&value, &mut pending, &mut blocks),
            Event::InlineHtml(value) => html.inline(&value, &mut pending),
            Event::SoftBreak => pending.push(" "),
            Event::HardBreak => pending.push("\n"),
            Event::TaskListMarker(checked) => {
                pending.list_marker = Some(if checked { "☑" } else { "☐" }.into())
            }
            Event::Rule => {
                pending.finish(&mut blocks);
                let mut rule = Block::new(BlockKind::Rule, "");
                rule.source_line = source_line;
                blocks.push(rule);
            }
            _ => {}
        }
        if starts_block {
            pending.source_line = source_line;
        }
    }
    pending.finish(&mut blocks);
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_lines_survive_display_math_images_and_nested_lists() {
        let b = parse("# 顶部\r\n\r\n正文\r\n\r\n$$\r\nx\r\n$$\r\n\r\n- 一\r\n- 二\r\n\r\n## 末尾");
        assert_eq!(
            b.iter().map(|v| v.source_line).collect::<Vec<_>>(),
            [0, 2, 4, 8, 9, 11]
        );
        let image = parse("![图](a.png)\n\n> 内容\n\n# 后文");
        assert_eq!(image.last().unwrap().source_line, 4);
    }

    #[test]
    fn centered_exam_headings_keep_levels_and_visible_text() {
        let blocks = parse(include_str!("../tools/reading-fixture.md"));
        let headings: Vec<_> = blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Heading(_)))
            .collect();
        assert_eq!(headings.len(), 4);
        for (i, level) in [2, 3, 2].iter().enumerate() {
            assert_eq!(headings[i].kind, BlockKind::Heading(*level));
            assert_eq!(headings[i].alignment, CellAlignment::Center);
            assert!(!headings[i].text.contains('<'));
        }
        assert!(
            blocks
                .iter()
                .any(|b| matches!(b.kind, BlockKind::Code(_)) && b.text.contains("<center>"))
        );
        assert_eq!(blocks.last().unwrap().text, "最后一行 · 全文结束");
    }
    #[test]
    fn grouped_exam_headings_are_separate_and_scoped() {
        let blocks =
            parse("<center>\n## **第一场** &amp; 材料\n### 第二场<br>下午\n</center>\n正文");
        assert_eq!(blocks.len(), 3, "{blocks:?}");
        assert_eq!(blocks[0].kind, BlockKind::Heading(2));
        assert_eq!(blocks[0].text, "第一场 & 材料");
        assert_eq!(blocks[0].styles[0].kind, InlineStyleKind::Strong);
        assert_eq!(blocks[1].kind, BlockKind::Heading(3));
        assert_eq!(blocks[1].text, "第二场\n下午");
        assert_eq!(blocks[1].alignment, CellAlignment::Center);
        assert_eq!(blocks[2].alignment, CellAlignment::Left);
        assert_eq!(blocks[2].text, "正文");
    }
    #[test]
    fn html_blocks_scoped_and_offline() {
        let b = parse(
            "<DIV align='center'>\n<h1>标题 &amp; 主题</h1>\n<p><strong>甲</strong><br/>乙</p>\n<img src=\"https://example.com\" alt=\"图示\">\n</DIV>\n\n普通正文\n\n<p style='text-align:right'>落款</p>",
        );
        assert_eq!(b.len(), 5, "{b:?}");
        assert_eq!(b[0].text, "标题 & 主题");
        assert_eq!(b[0].kind, BlockKind::Heading(1));
        assert_eq!(b[1].text, "甲\n乙");
        assert_eq!(b[1].styles[0].length_utf16, 1);
        assert_eq!(b[2].text, "图示");
        assert!(b.iter().take(3).all(
            |b| b.alignment == CellAlignment::Center && !matches!(b.kind, BlockKind::Image(_))
        ));
        assert_eq!(b[3].alignment, CellAlignment::Left);
        assert_eq!(b[4].alignment, CellAlignment::Right);
    }
    #[test]
    fn inline_styles_preserve_utf16() {
        let b = parse("😀<u>下划线</u><br><mark>强调</mark>与 \x60</center>\x60");
        assert_eq!(b[0].text, "😀下划线\n强调与 </center>");
        assert_eq!(b[0].styles[0].start_utf16, 2);
        assert_eq!(b[0].styles[1].start_utf16, 6);
    }
    #[test]
    fn unmatched_math_survives() {
        assert!(
            parse("起始 $$ x\n\n## 保留标题\n\n文件尾")
                .iter()
                .any(|b| b.text.contains("文件尾"))
        );
    }
    #[test]
    fn list_depth_tasks_footnotes_and_table_alt() {
        let b = parse(
            "1. 父\n   - 子\n2. 尾\n\n- [x] 完成\n\n正文[^1]\n\n[^1]: 注释\n\n| 名 | 图 |\n|--|--|\n| A | ![替代](a.png)<br>图注 |",
        );
        assert_eq!(b[1].depth, 1);
        assert_eq!(b[2].list_marker.as_deref(), Some("2."));
        assert_eq!(b[3].list_marker.as_deref(), Some("☑"));
        assert_eq!(b[4].text, "正文[1]");
        assert_eq!(b[5].text, "[1]  注释");
        assert!(b.last().unwrap().text.contains("替代\n图注"));
    }

    #[test]
    fn parses_common_readme_blocks() {
        let blocks = parse("# 标题\n\n正文 **加粗**。\n\n- 项目\n\n```rust\nfn main() {}\n```\n");
        assert_eq!(blocks[0], Block::new(BlockKind::Heading(1), "标题"));
        assert_eq!(blocks[1].kind, BlockKind::Paragraph);
        assert_eq!(blocks[1].text, "正文 加粗。");
        assert_eq!(blocks[1].styles[0].kind, InlineStyleKind::Strong);
        assert_eq!(blocks[2].kind, BlockKind::Bullet);
        assert_eq!(blocks[2].text, "项目");
        assert_eq!(blocks[2].list_marker.as_deref(), Some("•"));
        assert_eq!(
            blocks[3],
            Block {
                source_line: 6,
                ..Block::new(BlockKind::Code(Some("rust".into())), "fn main() {}")
            }
        );
    }

    #[test]
    fn never_executes_raw_html() {
        let blocks = parse("<script>alert('x')</script>");
        assert!(blocks.iter().any(|block| block.text.contains("script")));
    }

    #[test]
    fn retains_link_targets_and_image_sources() {
        let blocks = parse("访问 [OpenAI](https://openai.com)。\n\n![截图](images/a.png)");
        assert_eq!(blocks[0].links[0].target, "https://openai.com");
        assert_eq!(blocks[0].links[0].start_utf16, 3);
        assert_eq!(blocks[0].links[0].length_utf16, 6);
        assert_eq!(blocks[1].kind, BlockKind::Image("images/a.png".into()));
        assert_eq!(blocks[1].text, "截图");
    }

    #[test]
    fn retains_gfm_table_and_math_blocks() {
        let blocks = parse("| A | B |\n| - | - |\n| 1 | 2 |\n\n$$x^2$$");
        assert!(
            blocks
                .iter()
                .any(|block| matches!(block.kind, BlockKind::TableRow(true)))
        );
        assert!(
            blocks
                .iter()
                .any(|block| matches!(block.kind, BlockKind::TableRow(false)))
        );
        assert!(
            blocks
                .iter()
                .any(|block| matches!(block.kind, BlockKind::Math))
        );
    }

    #[test]
    fn renders_common_lightweight_math_without_exposing_tex_commands() {
        let blocks = parse("A $I\\text{-cup}$ and $\\alpha \\leq \\infty$");
        let text = blocks
            .iter()
            .map(|block| block.text.as_str())
            .collect::<String>();
        assert!(text.contains("I-cup"));
        assert!(text.contains("α ≤ ∞"));
        assert!(!text.contains("\\text"));
    }

    #[test]
    fn recognizes_latex_delimiters_but_leaves_code_untouched() {
        let blocks = parse(
            "正文 \\(h_{m,c}\\)。\n\n\\[\n\\frac{a_i}{b^2}\n\\]\n\n`\\(raw\\)`\n\n```tex\n\\[raw\\]\n```",
        );
        assert!(
            blocks
                .iter()
                .any(|block| matches!(block.kind, BlockKind::Math))
        );
        assert!(blocks.iter().any(|block| block.text.contains("h₍m,c₎")));
        assert!(blocks.iter().any(|block| block.text.contains("\\(raw\\)")));
        let formula = blocks
            .iter()
            .find(|block| matches!(block.kind, BlockKind::Math))
            .unwrap();
        assert!(formula.math_source.as_deref().unwrap().contains("\\frac"));
    }

    #[test]
    fn recognizes_inline_and_display_formulas() {
        let source = r#"第 \(k\) 块输出 \(\hat{s}_1,\hat{s}_2\)。

\[
C_{ij}^{(k)} = \frac{\langle \hat{s}_i^{(k)},\hat{s}_j^{(k+1)}\rangle}
{\|\hat{s}_i^{(k)}\|_2\|\hat{s}_j^{(k+1)}\|_2+\epsilon}.
\]

\[
E_T = \max\left(0,\frac{\Re\{T X^*\}}{|X|^2+\epsilon}\right).
\]"#;
        let blocks = parse(source);
        let formulas: Vec<_> = blocks
            .iter()
            .filter(|block| matches!(block.kind, BlockKind::Math))
            .collect();
        assert_eq!(formulas.len(), 2);
        assert!(formulas.iter().all(|block| block.math_source.is_some()));
        assert!(blocks[0].text.contains("s\u{302}₁"));
        assert!(!blocks[0].text.contains('\\'));
    }

    #[test]
    fn protects_multiline_formula_from_markdown_list_parsing() {
        let source = r#"目标函数：

\[
\min_y\; \lambda_m J_m(y) + \lambda_f J_f(y) + \lambda_b J_b(y)
+ \lambda_p J_{pressure}(y) + \lambda_a J_{artifact}(y).
\]

后文。"#;
        let blocks = parse(source);
        let formulas: Vec<_> = blocks
            .iter()
            .filter(|block| matches!(block.kind, BlockKind::Math))
            .collect();
        assert_eq!(formulas.len(), 1);
        let raw = formulas[0].math_source.as_deref().unwrap();
        assert!(raw.contains("+ \\lambda_p"));
        assert!(!blocks.iter().any(|block| {
            matches!(block.kind, BlockKind::Bullet) && block.text.contains("lambda_p")
        }));
        assert!(!blocks.iter().any(|block| block.text.contains("$$")));
    }

    #[test]
    fn display_delimiters_inside_code_are_never_extracted() {
        let blocks = parse("`$$x^2$$`\n\n```tex\n\\[y_1\\]\n```");
        assert!(
            !blocks
                .iter()
                .any(|block| matches!(block.kind, BlockKind::Math))
        );
        assert!(blocks.iter().any(|block| block.text.contains("$$x^2$$")));
        assert!(blocks.iter().any(|block| block.text.contains("\\[y_1\\]")));
    }

    #[test]
    fn retains_table_cells_and_alignment_metadata() {
        let blocks = parse("| 左 | 中 | 右 |\n|:---|:---:|---:|\n| A | B | C |");
        let rows: Vec<_> = blocks
            .iter()
            .filter(|block| matches!(block.kind, BlockKind::TableRow(_)))
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[1]
                .text
                .trim_end_matches('\u{1f}')
                .split('\u{1f}')
                .count(),
            3
        );
        assert_eq!(
            rows[0].table_alignments,
            vec![
                CellAlignment::Left,
                CellAlignment::Center,
                CellAlignment::Right
            ]
        );
    }

    #[test]
    fn retains_ordered_list_markers_and_inline_code() {
        let blocks = parse("1. run `git push`\n2. install");
        let bullets: Vec<_> = blocks
            .iter()
            .filter(|block| matches!(block.kind, BlockKind::Bullet))
            .collect();
        assert_eq!(bullets[0].list_marker.as_deref(), Some("1."));
        assert_eq!(bullets[1].list_marker.as_deref(), Some("2."));
        assert!(
            bullets[0]
                .styles
                .iter()
                .any(|style| style.kind == InlineStyleKind::Code)
        );
    }
}
