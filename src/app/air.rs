//! A 稿：顶部与目录共用命中、排版坐标。折叠时只重建可见索引。
use super::*;
pub(super) fn tools_start(width: f32) -> f32 {
    width - WINDOW_BUTTON * 3.
}
pub(super) fn tab_origin(_: f32) -> f32 {
    rail::W + 10.
}
pub(super) fn plus(g: TabGeometry) -> D2D_RECT_F {
    rect(
        g.tab_right + if g.overflow { 28. } else { 0. },
        7.,
        40.,
        39.,
    )
}
impl AppState {
    pub(super) fn draw_air_tabs(&self, t: &ID2D1DCRenderTarget, width: f32) -> Result<()> {
        let p = Palette::for_dark(self.dark);
        let ink = brush(t, p.text)?;
        let muted = brush(t, if self.dark { p.muted } else { 0x454852 })?;
        let tab = brush(t, p.active_tab)?;
        let inactive = brush(t, if self.dark { 0x1B2736 } else { 0xF7F8FB })?;
        let g = self.tab_geometry(width);
        let q = plus(g);
        self.feedback(t, q, ControlId::NewTab, false)?;
        let x = q.left + 20.;
        line(t, &muted, x - 8., 27., x + 8., 27., 1.6);
        line(t, &muted, x, 19., x, 35., 1.6);
        if g.overflow {
            for (id, cx, sign) in [
                (ControlId::TabPrevious, g.tab_left - 14., -1.),
                (ControlId::TabNext, g.tab_right + 14., 1.),
            ] {
                self.feedback(t, rect(cx - 14., 8., 28., 38.), id, false)?;
                for dy in [-5., 5.] {
                    line(
                        t,
                        &muted,
                        cx - sign * 2.5,
                        27. + dy,
                        cx + sign * 2.5,
                        27.,
                        1.4,
                    )
                }
            }
        }
        for (slot, doc) in self
            .documents
            .iter()
            .skip(g.start)
            .take(g.visible)
            .enumerate()
        {
            let i = g.start + slot;
            let active = self.active == i;
            let x = g.tab_left + g.offset(slot);
            let right = g.tab_left + g.offset(slot + 1) - 12.;
            let id = ControlId::Tab(i);
            let close = ControlId::TabClose(i);
            let box_r = rect(x, 7., right - x, 38.);
            fill(t, if active { &tab } else { &inactive }, box_r, 8.);
            self.feedback(t, box_r, id, false)?;
            chrome::document_icon(t, &muted, x + 16., 18., false);
            let reserve = if active { 44. } else { 18. }
                + if doc.save_status == SaveStatus::Clean {
                    0.
                } else {
                    17.
                };
            draw_single_line_ellipsis(
                &self.dwrite,
                t,
                &self.formats.nav,
                if active { &ink } else { &muted },
                &doc.title,
                x + 44.,
                13.,
                (right - x - 44. - reserve).max(1.),
                25.,
            )?;
            if doc.save_status != SaveStatus::Clean {
                let b = brush(
                    t,
                    if doc.save_status == SaveStatus::Dirty {
                        0xD94F4F
                    } else {
                        0x3C9B68
                    },
                )?;
                dot(t, &b, right - if active { 48. } else { 18. }, 26., 4.);
            }
            if active {
                let a = rect(right - 37., 11., 30., 31.);
                self.feedback(t, a, close, false)?;
                draw_close_icon(t, &muted, a, self.interaction.pressed == Some(close));
            }
        }
        Ok(())
    }
}

pub(super) const TOC_ROW: f32 = 37.;
pub(super) const TOC_FOOT: f32 = 72.;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outline_keeps_nested_fold_and_jump_identity() {
        let mut tree = toc_from_blocks(&markdown::parse(
            "## A\n#### A1\n##### A11\n### A2\n## B\n# C",
        ));
        assert_eq!(tree.rows, [(0, 1), (1, 1), (2, 1), (1, 1), (0, 2), (0, 3)]);
        tree.fold(1);
        tree.fold(0);
        assert_eq!(tree.visible, [0, 4, 5]);
        tree.fold(0);
        assert_eq!(tree.visible, [0, 1, 3, 4, 5]);
        assert_eq!(tree.get(2).unwrap().title, "A2");
        tree.fold(1);
        assert_eq!(tree.len(), 6);
    }
    #[test]
    fn air_reference_layout_and_controls() {
        let tabs = calculate_tab_geometry(2, 0, 1586.);
        assert_eq!(sidebar_width(1586.), 291.);
        assert_eq!(tabs.tab_left, 66.);
        assert_eq!(tabs.slot(205.), Some(0));
        assert_eq!(tabs.slot(345.), Some(1));
    }
    #[test]
    fn no_tab_collision_on_resize() {
        for width in (680..=2200).step_by(7) {
            let w = width as f32;
            for count in [0, 1, 2, 3, 7, 20] {
                for current in 0..count.max(1) {
                    let g = calculate_tab_geometry(count, current, w);
                    assert!(plus(g).right <= tools_start(w));
                    if count == 0 {
                        continue;
                    }
                    assert!(current >= g.start && current < g.start + g.visible);
                    for j in 0..g.visible {
                        let x = g.tab_left + g.offset(j + 1) - 34.;
                        assert_eq!(g.slot(x), Some(j));
                    }
                }
            }
        }
    }
}
pub(super) fn sidebar_width(width: f32) -> f32 {
    (width * 0.22).clamp(220., 291.)
}
pub(super) fn close_rect(p: D2D_RECT_F) -> D2D_RECT_F {
    rect(p.right - 48., p.top + 10., 38., 40.)
}
pub(super) fn rect(left: f32, top: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}
#[derive(Default, Clone)]
pub(super) struct Outline {
    pub all: Vec<TocEntry>,
    pub visible: Vec<usize>,
    // 相对于真实父级的层级，兼容从 H2 开始及跳级标题。
    rows: Vec<(usize, usize)>,
    folded: HashSet<usize>,
}
impl Outline {
    pub fn new(all: Vec<TocEntry>) -> Self {
        let mut stack = Vec::<u8>::new();
        let mut number = 0;
        let rows = all
            .iter()
            .map(|e| {
                while stack.last().is_some_and(|&n| n >= e.level) {
                    stack.pop();
                }
                if stack.is_empty() {
                    number += 1;
                }
                let depth = stack.len();
                stack.push(e.level);
                (depth, number)
            })
            .collect();
        Self {
            visible: (0..all.len()).collect(),
            rows,
            all,
            ..Default::default()
        }
    }
    pub fn get(&self, row: usize) -> Option<&TocEntry> {
        self.visible.get(row).map(|&i| &self.all[i])
    }
    pub fn len(&self) -> usize {
        self.visible.len()
    }
    pub fn is_empty(&self) -> bool {
        self.visible.is_empty()
    }
    fn branch(&self, i: usize) -> bool {
        self.all
            .get(i + 1)
            .is_some_and(|b| b.level > self.all[i].level)
    }
    fn fold(&mut self, row: usize) {
        let Some(&i) = self.visible.get(row) else {
            return;
        };
        if !self.branch(i) {
            return;
        }
        if !self.folded.remove(&i) {
            self.folded.insert(i);
        }
        self.visible.clear();
        let mut hidden = u8::MAX;
        for (idx, entry) in self.all.iter().enumerate() {
            if entry.level > hidden {
                continue;
            }
            self.visible.push(idx);
            hidden = if self.folded.contains(&idx) {
                entry.level
            } else {
                u8::MAX
            };
        }
    }
    fn indent(&self, i: usize) -> f32 {
        let depth = self.rows[i].0;
        9. + depth.min(5) as f32 * 14.
    }
}
pub(super) fn line(
    t: &ID2D1DCRenderTarget,
    b: &ID2D1SolidColorBrush,
    x: f32,
    y: f32,
    u: f32,
    v: f32,
    w: f32,
) {
    unsafe { t.DrawLine(Vector2 { X: x, Y: y }, Vector2 { X: u, Y: v }, b, w, None) }
}
pub(super) fn fill(t: &ID2D1DCRenderTarget, b: &ID2D1SolidColorBrush, r: D2D_RECT_F, radius: f32) {
    unsafe {
        t.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: radius,
                radiusY: radius,
            },
            b,
        )
    }
}
pub(super) fn dot(t: &ID2D1DCRenderTarget, b: &ID2D1SolidColorBrush, x: f32, y: f32, r: f32) {
    unsafe {
        t.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: x, Y: y },
                radiusX: r,
                radiusY: r,
            },
            b,
        )
    }
}
impl AppState {
    pub(super) fn outline_control(&self, row: usize, x: f32) -> ControlId {
        if self.search.open {
            return ControlId::Match(row);
        }
        if self.editing {
            return ControlId::Source(row);
        }
        let toc = &self.documents[self.active].toc;
        let i = toc.visible[row];
        if toc.branch(i) && x < rail::W + toc.indent(i) + 25. {
            ControlId::TocFold(row)
        } else {
            ControlId::TocRow(row)
        }
    }
    pub(super) fn fold_outline(&mut self, row: usize) {
        let toc = &mut self.documents[self.active].toc;
        let active = self
            .toc_active_row
            .and_then(|k| toc.visible.get(k).copied());
        toc.fold(row);
        self.toc_active_row =
            active.map(|i| toc.visible.partition_point(|&j| j <= i).saturating_sub(1));
        self.interaction.keyboard_focus = None;
        self.toc_scroll = self.toc_scroll.min(row);
    }
    pub(super) fn draw_air_outline(&self, t: &ID2D1DCRenderTarget, g: TocGeometry) -> Result<()> {
        let p = g.panel;
        let doc = &self.documents[self.active];
        let toc = &doc.toc;
        let k = self.toc_animation_progress();
        let dx = p.left - 3. * (1. - k);
        let palette = Palette::for_dark(self.dark);
        let ink = |rgb| brush_with_alpha(t, rgb, k);
        let bg = ink(if self.dark { 0x121923 } else { 0xF7F8FA })?;
        let muted = ink(if self.dark { 0xB9C4D7 } else { 0x484C55 })?;
        let dark = ink(palette.text)?;
        let selection = ink(if self.dark { palette.accent } else { 0x293976 })?;
        let blue = ink(palette.accent)?;
        let edge = ink(palette.border)?;
        fill(t, &bg, p, 0.);
        fill(
            t,
            &edge,
            rect(p.right - 1., p.top, 1., p.bottom - p.top),
            0.,
        );
        let nav = &self.formats.outline;
        draw_text(
            &self.dwrite,
            t,
            &self.formats.ui,
            &muted,
            "目录",
            22. + dx,
            p.top + 20.,
            140.,
        )?;
        self.feedback(t, close_rect(p), ControlId::TocClose, false)?;
        for x in [p.right - 32., p.right - 26.] {
            let y = p.top + 30.;
            line(t, &muted, x + 3., y - 5., x - 2., y, 1.5);
            line(t, &muted, x - 2., y, x + 3., y + 5., 1.5);
        }
        let start = self.side_scroll().min(g.max_offset);
        for (row, &i) in toc
            .visible
            .iter()
            .skip(start)
            .take(g.visible_rows)
            .enumerate()
        {
            let entry = &toc.all[i];
            let pos = start + row;
            let id = ControlId::TocRow(pos);
            let toggle = ControlId::TocFold(pos);
            let selected = self.toc_active_row == Some(pos);
            let x = toc.indent(i) + dx;
            let y = g.rows_top + (row as f32 + 0.5) * TOC_ROW;
            let (depth, _) = toc.rows[i];
            let bounds = rect(x, y - 17., p.right - x - 15., 34.);
            let hover = self
                .control_hover_amount(id)
                .max(self.control_hover_amount(toggle));
            let pressed = matches!(self.interaction.pressed,Some(c) if c==id||c==toggle);
            let alpha = if pressed {
                0.18
            } else {
                hover * 0.07 + self.control_feedback_amount(id) * 0.10
            };
            if selected {
                fill(t, &ink(palette.active_tab)?, bounds, 7.);
            }
            if alpha > 0. {
                fill(
                    t,
                    &brush_with_alpha(t, palette.accent, alpha * k)?,
                    bounds,
                    7.,
                );
            }
            if self.interaction.keyboard_focus == Some(id) {
                unsafe {
                    t.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: bounds,
                            radiusX: 7.,
                            radiusY: 7.,
                        },
                        &blue,
                        1.,
                        None,
                    )
                }
            }
            let cx = x + 13.;
            if toc.branch(i) {
                let c = if selected { &blue } else { &muted };
                for d in [-4., 4.] {
                    if toc.folded.contains(&i) {
                        line(t, c, cx - 2., y + d, cx + 2., y, 1.5)
                    } else {
                        line(t, c, cx + d, y - 2., cx, y + 2., 1.5)
                    }
                }
            }
            if selected {
                fill(t, &blue, rect(x, y - 11., 2.5, 22.), 1.25);
            }
            let label = x + 26.;
            let fg = if selected {
                &selection
            } else if depth == 0 {
                &dark
            } else {
                &muted
            };
            draw_single_line_ellipsis(
                &self.dwrite,
                t,
                nav,
                fg,
                &entry.title,
                label,
                y - 12.,
                (p.right - label - 22.).max(1.),
                28.,
            )?;
        }
        if let Some(thumb) = g.thumb {
            fill(
                t,
                &ink(if self.dark { 0x556175 } else { 0xCDD1DD })?,
                thumb,
                2.5,
            );
        }
        let range = (doc.content_height - (p.bottom - TOP_BAR)).max(0.);
        let ratio = if range < 1. {
            1.
        } else {
            (doc.scroll / range).clamp(0., 1.)
        };
        let w = p.right - p.left - 88.;
        let y = p.bottom - 39.;
        let pct = format!("{:.0}%", ratio * 100.);
        let number = text_layout(&self.dwrite, &self.formats.ui, &pct, 70.)?;
        unsafe {
            number.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            t.DrawTextLayout(
                Vector2 {
                    X: p.right - 90.,
                    Y: y,
                },
                &number,
                &muted,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
        fill(
            t,
            &ink(if self.dark { 0x324258 } else { 0xDFE2EA })?,
            rect(p.left + 20., y + 9., w, 2.5),
            1.25,
        );
        if ratio > 0. {
            fill(t, &blue, rect(p.left + 20., y + 9., w * ratio, 2.5), 1.25);
        }
        Ok(())
    }
}
