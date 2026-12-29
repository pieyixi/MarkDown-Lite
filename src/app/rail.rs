//! Tools stay put. Search borrows the outline pane, never the menu origin.
use super::*;
use air::{fill, line, rect};
pub(super) const W: f32 = 56.;
pub(super) const SOURCE_TIMER: usize = 5;
pub(super) const CARET: u32 = WM_APP + 20;
fn items(h: f32) -> [(ControlId, f32); 6] {
    [
        (ControlId::TocLauncher, 85.),
        (ControlId::EmptyOpen, 135.),
        (ControlId::ToolSearch, 185.),
        (ControlId::ToolEdit, 235.),
        (ControlId::Theme, h - 84.),
        (ControlId::ToolSettings, h - 34.),
    ]
}
fn tile(y: f32) -> D2D_RECT_F {
    rect(7., y - 21., 42., 42.)
}
pub(super) fn hit(x: f32, y: f32, h: f32) -> Option<ControlId> {
    items(h)
        .into_iter()
        .find(|(_, cy)| point_in_rect(x, y, tile(*cy)))
        .map(|i| i.0)
}

// Clip on scalar boundaries, with just enough context before the match.
fn snippet(units: &[u16], pos: usize, len: usize) -> (String, DWRITE_TEXT_RANGE) {
    let pos = pos.min(units.len());
    let mut from = pos.saturating_sub(5);
    if units
        .get(from)
        .is_some_and(|c| (0xdc00..=0xdfff).contains(c))
    {
        from += 1;
    }
    from = from.min(pos);
    if let Some(last) = units[from..pos].iter().rposition(|&c| c == 10 || c == 13) {
        from += last + 1;
    }
    let mut end = (pos + 42).min(units.len());
    if let Some(n) = units[pos..end].iter().position(|&c| c == 10 || c == 13) {
        end = pos + n;
    }
    if end > pos && (0xd800..=0xdbff).contains(&units[end - 1]) {
        end -= 1;
    }
    (
        String::from_utf16_lossy(&units[from..end]).replace(['\t', '\u{1f}'], " "),
        DWRITE_TEXT_RANGE {
            startPosition: (pos - from) as u32,
            length: len.min(end - pos) as u32,
        },
    )
}

// RichEdit uses UTF-16 with single CRs. Display line numbers change on wrap.
#[derive(Default)]
pub(super) struct SourceIndex {
    rows: Vec<(usize, u8, String)>,
    starts: Vec<i32>,
    scroll: usize,
    current: Option<usize>,
    line: usize,
    pub pending: bool,
}
impl SourceIndex {
    pub(super) fn position(&self, i: usize) -> i32 {
        self.starts.get(i).copied().unwrap_or(0)
    }
    pub(super) fn line_at(&self, pos: i32) -> usize {
        self.starts.partition_point(|&v| v <= pos).saturating_sub(1)
    }
    fn build(text: &str) -> Self {
        use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
        let mut s = Self::default();
        let mut byte_starts = vec![0];
        s.starts.push(0);
        let mut pos = 0;
        for (i, c) in text.char_indices() {
            pos += c.len_utf16() as i32;
            if c == '\n' {
                byte_starts.push(i + 1);
                s.starts.push(pos);
            }
        }
        let mut title = None;
        for (e, range) in Parser::new_ext(
            text,
            Options::ENABLE_GFM
                | Options::ENABLE_TABLES
                | Options::ENABLE_STRIKETHROUGH
                | Options::ENABLE_TASKLISTS,
        )
        .into_offset_iter()
        {
            match e {
                Event::Start(Tag::Heading { level, .. }) => {
                    let line = byte_starts.partition_point(|&b| b <= range.start) - 1;
                    title = Some((line, level as u8, String::new()));
                }
                Event::Text(v) | Event::Code(v) => {
                    if let Some((_, _, t)) = &mut title {
                        t.push_str(&v)
                    }
                }
                Event::End(TagEnd::Heading(_)) => {
                    if let Some(mut item) = title.take() {
                        if item.2.is_empty() {
                            item.2.push_str("未命名标题")
                        }
                        s.rows.push(item);
                    }
                }
                _ => (),
            }
        }
        s
    }
}
impl AppState {
    pub(super) fn reset_source(&mut self) {
        self.desk.source = Default::default();
        self.toc_active_row = None;
        if self.editing {
            let mut client = RECT::default();
            unsafe {
                let _ = GetClientRect(self.hwnd, &mut client);
            }
            self.toc_open = self.settings.show_outline.unwrap_or(client.right >= 1000);
            self.toc_target_open = self.toc_open;
            self.toc_animation = None;
        }
        self.update_source();
    }
    pub(super) fn sync_caret(&mut self, reveal: bool) {
        if !self.editing || self.edit_control.is_invalid() {
            return;
        }
        let pos = navigation::editor_position(self.edit_control).1;
        let s = &mut self.desk.source;
        let line = s.line_at(pos);
        let old = s.current;
        let changed = s.line != line;
        s.line = line;
        s.current = s.rows.partition_point(|v| v.0 <= line).checked_sub(1);
        if !self.search.open && self.toc_open && (reveal || changed || old != s.current) {
            if (reveal || old != s.current)
                && let Some(i) = s.current
            {
                self.reveal_side(i);
            }
            unsafe { invalidate(self.hwnd) }
        }
    }
    pub(super) fn update_source(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), SOURCE_TIMER);
        }
        if !self.editing {
            return;
        }
        if let Some(text) = self
            .documents
            .get(self.active)
            .and_then(|d| d.draft.as_deref())
        {
            let mut s = SourceIndex::build(text);
            s.scroll = self.desk.source.scroll;
            self.desk.source = s;
        }
        self.sync_caret(true);
    }
    pub(super) fn source_jump(&mut self, i: usize) {
        if self.desk.source.pending {
            self.update_source();
        }
        let s = &self.desk.source;
        let Some((line, _, _)) = s.rows.get(i) else {
            return;
        };
        let pos = s.position(*line);
        unsafe {
            let _ = SetFocus(Some(self.edit_control));
            editor::select(
                self.edit_control,
                editor::Range {
                    start: pos,
                    end: pos,
                },
            );
        }
        self.sync_caret(true);
    }
    pub(super) fn side_width(&self, w: f32) -> f32 {
        if self.desk.focus {
            return 0.;
        }
        W + if self.search.open || (self.toc_open && self.has_outline()) {
            air::sidebar_width(w)
        } else {
            0.
        }
    }
    pub(super) fn side_len(&self) -> usize {
        if self.search.open {
            self.search.len()
        } else if self.editing {
            self.desk.source.rows.len()
        } else {
            self.documents.get(self.active).map_or(0, |d| d.toc.len())
        }
    }
    pub(super) fn side_scroll(&self) -> usize {
        if self.search.open {
            self.desk.match_scroll
        } else if self.editing {
            self.desk.source.scroll
        } else {
            self.toc_scroll
        }
    }
    pub(super) fn scroll_side(&mut self, offset: usize) {
        if self.search.open {
            self.desk.match_scroll = offset
        } else if self.editing {
            self.desk.source.scroll = offset
        } else {
            self.toc_scroll = offset
        }
    }
    pub(super) fn reveal_side(&mut self, i: usize) {
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        if let Some(g) = self.toc_geometry(client.right as f32, client.bottom as f32) {
            self.scroll_side(
                self.side_scroll()
                    .min(i)
                    .max((i + 1).saturating_sub(g.visible_rows))
                    .min(g.max_offset),
            );
        }
    }
    pub(super) fn resize_source(&self) {
        if self.editing {
            let mut r = RECT::default();
            unsafe {
                let _ = GetClientRect(self.hwnd, &mut r);
                self.resize_edit_control(r.right, r.bottom);
            }
        }
    }
}
impl AppState {
    pub(super) fn draw_strip(&self, t: &ID2D1DCRenderTarget, height: f32) -> Result<()> {
        if self.desk.focus {
            return Ok(());
        }
        let p = Palette::for_dark(self.dark);
        let edge = brush(t, p.border)?;
        let ink = brush(t, if self.dark { p.text } else { 0x373C46 })?;
        let active = brush(t, p.accent)?;
        let dim = brush_with_alpha(t, p.muted, 0.5)?;
        let bg = brush(t, if self.dark { 0x121923 } else { 0xf9fafc })?;
        fill(t, &bg, rect(0., 0., W, height), 0.);
        fill(t, &edge, rect(W - 1., 0., 1., height), 0.);
        self.feedback(
            t,
            workspace::logo(W),
            ControlId::Logo,
            self.desk.popup.is_some(),
        )?;
        // Original white outline in assets/app-icon.png, centered in the strip.
        unsafe {
            use windows::Win32::Graphics::Direct2D::{Common::*, ID2D1Brush};
            let path = self.d2d.CreatePathGeometry()?;
            let sink = path.Open()?;
            let pt = |x: f32, y: f32| Vector2 {
                X: 28. + (x - 662.) * 0.039,
                Y: 27. + (y - 635.) * 0.039,
            };
            sink.BeginFigure(pt(349., 296.), D2D1_FIGURE_BEGIN_FILLED);
            for (x, y) in [
                (452., 296.),
                (617., 495.),
                (782., 296.),
                (885., 296.),
                (885., 796.),
                (975., 796.),
                (825., 974.),
                (674., 796.),
                (768., 796.),
                (768., 493.),
                (617., 677.),
                (465., 493.),
                (465., 799.),
                (349., 799.),
            ] {
                sink.AddLine(pt(x, y));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            t.FillGeometry(&path, &active, None::<&ID2D1Brush>);
        }
        for (id, y) in items(height) {
            let on = match id {
                ControlId::TocLauncher => self.toc_target_open && !self.search.open,
                ControlId::ToolSearch => self.search.open,
                ControlId::ToolEdit => self.editing,
                ControlId::ToolSettings => self.settings_open,
                _ => false,
            };
            let disabled = (id == ControlId::TocLauncher && !self.has_outline())
                || (self.documents.is_empty()
                    && matches!(id, ControlId::ToolEdit | ControlId::ToolSearch));
            let q = tile(y);
            if !disabled {
                self.feedback(t, q, id, on)?;
            }
            let b = if disabled {
                &dim
            } else if on {
                &active
            } else {
                &ink
            };
            let stroke = |a, b1, c, d| line(t, b, 28. + a, y + b1, 28. + c, y + d, 1.5);
            let circle = |x, y, r| unsafe {
                t.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: x, Y: y },
                        radiusX: r,
                        radiusY: r,
                    },
                    b,
                    1.5,
                    None,
                )
            };
            match id {
                ControlId::TocLauncher => {
                    unsafe {
                        t.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: rect(19., y - 8., 18., 16.),
                                radiusX: 3.,
                                radiusY: 3.,
                            },
                            b,
                            1.5,
                            None,
                        )
                    }
                    stroke(-3., -8., -3., 8.);
                }
                ControlId::EmptyOpen => {
                    for (a, b1, c, d) in [
                        (-9., 7., -9., -7.),
                        (-9., -7., -3., -7.),
                        (-3., -7., 0., -4.),
                        (0., -4., 7., -4.),
                        (7., -4., 7., -1.),
                        (-9., 7., -6., -1.),
                        (-6., -1., 10., -1.),
                        (10., -1., 7., 7.),
                        (7., 7., -9., 7.),
                    ] {
                        stroke(a, b1, c, d);
                    }
                }
                ControlId::ToolSearch => {
                    circle(26., y - 2., 6.);
                    stroke(2., 2., 8., 8.);
                }
                ControlId::ToolEdit => chrome::document_icon(t, b, 20., y - 10., true),
                ControlId::Theme if self.dark => {
                    circle(28., y, 4.5);
                    for i in 0..8 {
                        let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                        stroke(c * 7., s * 7., c * 9.5, s * 9.5);
                    }
                }
                ControlId::Theme => {
                    let mut prev = (-1., -8.);
                    for (cx, cy, r, start, end) in
                        [(0., 0., 8., -1.696, -6.16), (6., -6., 7.28, 1.29, 3.42)]
                    {
                        for i in 1..=26 {
                            let a: f32 = start + (end - start) * i as f32 / 26.;
                            let next = (cx + r * a.cos(), cy + r * a.sin());
                            stroke(prev.0, prev.1, next.0, next.1);
                            prev = next;
                        }
                    }
                }
                ControlId::ToolSettings => {
                    circle(28., y, 3.);
                    let mut prev = (0., 0.);
                    for i in 0..=32 {
                        let a = (i as f32 - 0.5) * std::f32::consts::PI / 16.;
                        let radius = if i % 4 < 2 { 9. } else { 6.8 };
                        let next = (radius * a.cos(), radius * a.sin());
                        if i > 0 {
                            stroke(prev.0, prev.1, next.0, next.1);
                        }
                        prev = next;
                    }
                }
                _ => unreachable!(),
            }
        }
        Ok(())
    }
    pub(super) fn draw_side_list(&self, t: &ID2D1DCRenderTarget, g: TocGeometry) -> Result<()> {
        let p = g.panel;
        let colors = Palette::for_dark(self.dark);
        let bg = brush(t, if self.dark { 0x121923 } else { 0xf7f8fa })?;
        let ink = brush(t, colors.text)?;
        let muted = brush(t, colors.muted)?;
        let active = brush(t, colors.accent)?;
        let edge = brush(t, colors.border)?;
        let small = &self.formats.ui;
        let search = self.search.open;
        let match_ink = brush(t, if self.dark { 0xA6CBFF } else { 0x3547C5 })?;
        let label = |text: &str, x, y, w| {
            draw_single_line_ellipsis(&self.dwrite, t, small, &muted, text, x, y, w, 22.)
        };
        fill(t, &bg, p, 0.);
        fill(
            t,
            &edge,
            rect(p.right - 1., p.top, 1., p.bottom - p.top),
            0.,
        );
        label(
            if search { "查找" } else { "文档结构" },
            p.left + 18.,
            p.top + 20.,
            135.,
        )?;
        let close = air::close_rect(p);
        let id = if search {
            ControlId::SearchClose
        } else {
            ControlId::TocClose
        };
        self.feedback(t, close, id, false)?;
        draw_close_icon(t, &muted, close, self.interaction.pressed == Some(id));
        let n = self.side_len();
        let s = &self.desk.source;
        if search {
            let r = rect(p.left + 12., p.top + 52., p.right - p.left - 24., 40.);
            let surface = brush(t, if self.dark { 0x20262d } else { 0xf7f9fc })?;
            fill(t, &surface, r, 8.);
            unsafe {
                t.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: 8.,
                        radiusY: 8.,
                    },
                    if GetFocus() == self.search_control {
                        &active
                    } else {
                        &edge
                    },
                    1.25,
                    None,
                );
            }
            label(
                &format!("{} / {}", (self.search.current + 1).min(n), n),
                r.left + 4.,
                r.bottom + 10.,
                r.right - r.left - if self.editing { 120. } else { 72. },
            )?;
            self.draw_find_steps(t, r, &muted)?;
            if self.editing {
                self.draw_replace(t, r)?;
            }
        } else {
            label(
                &format!("第 {} 行   ·   {} 个标题", s.line + 1, n),
                p.left + 18.,
                p.bottom - 37.,
                p.right - p.left - 26.,
            )?;
        }
        if n == 0 {
            label(
                if !search {
                    "暂无标题"
                } else if self.search.query.is_empty() {
                    "输入关键词"
                } else {
                    "没有匹配结果"
                },
                p.left + 18.,
                g.rows_top + 8.,
                155.,
            )?;
        }
        let start = self.side_scroll().min(g.max_offset);
        let doc = &self.documents[self.active];
        for i in start..(start + g.visible_rows).min(n) {
            let y = g.rows_top + (i - start) as f32 * TOC_ROW;
            let mid = y + TOC_ROW / 2.;
            let tile = rect(p.left + 8., y + 1., p.right - p.left - 20., TOC_ROW - 2.);
            let (id, on) = if search {
                (ControlId::Match(i), self.search.current == i)
            } else {
                (ControlId::Source(i), s.current == Some(i))
            };
            self.feedback(t, tile, id, on)?;
            let title = |v: &str, x, w| {
                draw_single_line_ellipsis(
                    &self.dwrite,
                    t,
                    &self.formats.outline,
                    if on { &active } else { &ink },
                    v,
                    x,
                    mid - 12.,
                    w,
                    25.,
                )
            };
            if search {
                let (value, range) = if self.editing {
                    let hit = self.search.editor_matches[i];
                    snippet(
                        &self.search.source,
                        hit.start as usize,
                        (hit.end - hit.start) as usize,
                    )
                } else {
                    let search::Hit {
                        block: index,
                        start: offset,
                        length,
                    } = self.search.matches[i];
                    let Some(block) = doc.blocks.get(index) else {
                        continue;
                    };
                    let start = offset.saturating_sub(6);
                    let units: Vec<_> = block
                        .text
                        .encode_utf16()
                        .skip(start as usize)
                        .take(50)
                        .collect();
                    snippet(&units, (offset - start) as usize, length as usize)
                };
                let layout = ellipsis_layout(
                    &self.dwrite,
                    &self.formats.outline,
                    &value,
                    tile.right - tile.left - 20.,
                    25.,
                )?;
                unsafe {
                    if range.length > 0 {
                        layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range)?;
                        layout.SetDrawingEffect(&match_ink, range)?;
                    }
                    t.DrawTextLayout(
                        Vector2 {
                            X: tile.left + 10.,
                            Y: mid - 12.,
                        },
                        &layout,
                        &ink,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
            } else {
                let (row, level, v) = &s.rows[i];
                label(&format!("H{level}"), tile.left + 9., mid - 10., 27.)?;
                title(v, tile.left + 38., tile.right - tile.left - 90.)?;
                let num = (row + 1).to_string();
                label(
                    &num,
                    tile.right - 10. - 8. * num.len() as f32,
                    mid - 10.,
                    49.,
                )?;
            }
        }
        if let Some(thumb) = g.thumb {
            fill(
                t,
                &brush(t, if self.dark { 0x556175 } else { 0xCDD1DD })?,
                thumb,
                3.,
            )
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snippets_keep_surrogates_and_stop_at_line_breaks() {
        let u: Vec<_> = "🙂测试测试key\n另一行".encode_utf16().collect();
        let (v, range) = snippet(&u, 6, 3);
        assert_eq!(v, "测试测试key");
        assert_eq!(range.startPosition, 4);
        assert_eq!(snippet(&u, 10, 1).0, "另一行");
    }
    #[test]
    fn source_lines_ignore_wrap_and_code() {
        let text = "前言🌱\n```\n# ignore\n```\n## **标题**\n\n内容\n---";
        let s = SourceIndex::build(text);
        assert_eq!(s.rows, vec![(4, 2, "标题".into()), (6, 2, "内容".into())]);
        assert_eq!(
            s.position(4),
            text.split("##").next().unwrap().encode_utf16().count() as i32
        );
        assert_eq!(s.line_at(s.position(6)), 6);
    }
}
