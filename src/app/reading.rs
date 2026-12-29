//! 测量、绘制、目录定位使用相同的 DirectWrite 版式和间距。
use super::*;

#[derive(Clone, Default)]
pub(super) struct Positions {
    key: (u32, u32, bool, usize, u64),
    pub ends: Vec<f32>,
    pub last_max: f32,
    widths: Vec<f32>,
}
impl AppState {
    // 变更栏宽或缩放时，保留屏幕顶部的段落及其内部阅读进度。
    pub(super) fn reflow_anchor(&mut self, width: f32) -> Result<()> {
        let d = &self.documents[self.active];
        let cache = d.positions.borrow();
        if cache.ends.is_empty()
            || (cache.key.0 == width.to_bits()
                && cache.key.1 == self.zoom.to_bits()
                && cache.key.2 == self.settings.code_wrap
                && cache.key.4 == self.desk.generation)
        {
            return Ok(());
        }
        if cache.last_max > 0.
            && (cache.last_max - d.scroll).abs() < 0.5
            && cache.ends.len() == d.blocks.len()
        {
            drop(cache);
            self.measure_until(width, d.blocks.len(), f32::INFINITY)?;
            let end = d.positions.borrow().ends.last().copied().unwrap_or(0.);
            self.documents[self.active].scroll = end + TOP_BAR + 97. + BANNER_HEIGHT;
            return Ok(());
        }
        let index = cache.ends.partition_point(|end| *end <= d.scroll);
        if index >= cache.ends.len() {
            return Ok(());
        }
        let start = index.checked_sub(1).map_or(0., |i| cache.ends[i]);
        let fraction = (d.scroll - start) / (cache.ends[index] - start).max(1.);
        drop(cache);
        self.measure_until(width, index + 1, f32::INFINITY)?;
        let cache = d.positions.borrow();
        let start = index.checked_sub(1).map_or(0., |i| cache.ends[i]);
        let offset = start + fraction * (cache.ends[index] - start);
        drop(cache);
        self.documents[self.active].scroll = offset;
        Ok(())
    }
    pub(super) fn column(&self, width: f32) -> (f32, f32) {
        let side = self.side_width(width);
        let content = custom_width(width - side, self.zoom, self.settings.typography.width);
        let x = side + ((width - side - content) * 0.5 - 9.).max(20.);
        (x, content)
    }

    // 每个文档只记块末位置，不长期持有字体布局。按屏延伸，跳转时补齐目标前缀。
    pub(super) fn measure_until(&self, width: f32, count: usize, limit: f32) -> Result<()> {
        let d = &self.documents[self.active];
        let mut cache = d.positions.borrow_mut();
        let key = (
            width.to_bits(),
            self.zoom.to_bits(),
            self.settings.code_wrap,
            self.remote_images.len(),
            self.desk.generation,
        );
        if cache.key != key {
            *cache = Positions {
                key,
                ..Default::default()
            };
        }
        let mut offset = cache.ends.last().copied().unwrap_or(0.);
        while cache.ends.len() < count.min(d.blocks.len()) && offset <= limit {
            let i = cache.ends.len();
            let b = &d.blocks[i];
            let (top, bottom) = gaps(
                b,
                i.checked_sub(1).map(|j| &d.blocks[j]),
                self.zoom,
                self.settings.typography.paragraph,
            );
            let height = match &b.kind {
                BlockKind::Rule => 1.,
                BlockKind::Image(src) => self.image_height(src),
                BlockKind::TableRow(header) => {
                    if *header || cache.widths.is_empty() {
                        cache.widths = table_widths(&d.blocks[i..], width, self.zoom);
                    }
                    self.row_layout(b, &cache.widths)?.1
                }
                BlockKind::Math => {
                    self.formula_box(b.math_source.as_deref().unwrap_or(&b.text), width)?
                        .2
                }
                _ => {
                    self.paragraph(b, width)?.height
                        + if matches!(b.kind, BlockKind::Code(_)) {
                            56.
                        } else {
                            0.
                        }
                }
            };
            offset += top + height + bottom;
            cache.ends.push(offset);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn column_width(width: f32, zoom: f32) -> f32 {
    custom_width(width, zoom, 996.)
}
fn custom_width(width: f32, zoom: f32, limit: f32) -> f32 {
    let gutter = (width * 0.055).clamp(22., 52.);
    let max = (width - 2. * gutter).max(1.);
    if limit == 0. {
        max
    } else {
        (limit * zoom.sqrt()).min(max)
    }
}

pub(super) fn gaps(block: &Block, previous: Option<&Block>, z: f32, gap: f32) -> (f32, f32) {
    let (mut top, bottom) = match block.kind {
        BlockKind::Heading(1) => (26., 5.),
        BlockKind::Heading(2) => (18., 9.),
        BlockKind::Heading(_) => (18., 9.),
        BlockKind::Rule => (19., 16.),
        BlockKind::Bullet => (3., 4.),
        BlockKind::Quote => (12., 26.),
        BlockKind::TableRow(header) => (if header { 3. } else { 0. }, 0.),
        BlockKind::Paragraph if block.alignment == CellAlignment::Center => (2., 8.),
        BlockKind::Code(_) | BlockKind::Image(_) | BlockKind::Math => (9., 12.),
        _ => (gap.min(5.), (gap - 5.).max(0.)),
    };
    if previous.is_none() {
        top = 0.;
    } else if matches!(block.kind, BlockKind::Heading(_))
        && previous.is_some_and(|p| matches!(p.kind, BlockKind::Heading(_) | BlockKind::Rule))
    {
        top = 11.;
    } else if previous.is_some_and(|p| matches!(p.kind, BlockKind::TableRow(_)))
        && !matches!(block.kind, BlockKind::TableRow(_))
    {
        top += 15.;
    }
    (top * z, bottom * z)
}

fn alignment(value: CellAlignment) -> windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT {
    match value {
        CellAlignment::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
        CellAlignment::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
        CellAlignment::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
    }
}
pub(super) struct RowCell<'a> {
    pub value: &'a str,
    pub layout: IDWriteTextLayout,
    pub offset: u32,
    pub x: f32,
    pub width: f32,
    pub height: f32,
    pub top: f32,
}
pub(super) struct Paragraph {
    pub layout: IDWriteTextLayout,
    pub inset: f32,
    pub height: f32,
    pub marker: Option<(IDWriteTextLayout, f32, u32)>,
}

// Leading space on the first cluster, not extra characters.
pub(super) fn indent_first(
    layout: &IDWriteTextLayout,
    s: &Typography,
    z: f32,
    text: &str,
) -> Result<()> {
    use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout1;
    use windows::core::Interface;
    if s.indent
        && let Some(first) = text.chars().next()
        && let Ok(l) = layout.cast::<IDWriteTextLayout1>()
    {
        let range = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: first.len_utf16() as u32,
        };
        let (mut leading, mut trailing, mut min) = (0., 0., 0.);
        unsafe {
            l.GetCharacterSpacing(0, &mut leading, &mut trailing, &mut min, None)?;
            l.SetCharacterSpacing(2. * (s.size * z + trailing), trailing, min, range)?;
        }
    }
    Ok(())
}

// 固定同一张表的列边界。给短列保底，长列按采样宽度分配剩余空间。
pub(super) fn table_widths(blocks: &[Block], width: f32, z: f32) -> Vec<f32> {
    let n = blocks[0].table_alignments.len().max(1);
    let mut weights = vec![2.0f32; n];
    for row in blocks
        .iter()
        .take(96)
        .take_while(|r| matches!(r.kind, BlockKind::TableRow(_)))
    {
        for (w, cell) in weights.iter_mut().zip(row.text.split('\u{1f}')) {
            let units = cell
                .chars()
                .take(48)
                .map(|c| if c.is_ascii() { 1. } else { 1.85 })
                .sum::<f32>();
            *w = w.max(units.min(42.));
        }
    }
    // 极窄时按列顺序上下排，避免一列连单个汉字都容不下。
    if width / (n as f32) < 32. * z {
        return vec![width];
    }
    let base = (width * 0.39 / n as f32)
        .max(52. * z)
        .min(width * 0.85 / n as f32);
    // Leave a little more breathing room at the unbordered right edge.
    let trailing = (width * 0.012).min(12. * z);
    let remaining = width - base * n as f32 - trailing;
    let sum = weights.iter().sum::<f32>();
    for w in &mut weights {
        *w = base + remaining * *w / sum;
    }
    if let Some(last) = weights.last_mut() {
        *last += trailing;
    }
    weights
}

impl AppState {
    pub(super) fn paragraph(&self, b: &Block, width: f32) -> Result<Paragraph> {
        let f = &self.formats;
        let format = match b.kind {
            BlockKind::Heading(1) => &f.h1,
            BlockKind::Heading(2) => &f.h2,
            BlockKind::Heading(_) => &f.h3,
            BlockKind::Code(_) => &f.code,
            BlockKind::Paragraph if b.alignment == CellAlignment::Center => &f.subtitle,
            _ => &f.body,
        };
        let z = self.zoom;
        let mut marker = None;
        let (inset, right) = match b.kind {
            BlockKind::Bullet => {
                let x = (22. * b.depth as f32 * z).min(width * 0.32);
                let mut advance = 22. * z;
                if let Some(label) = &b.list_marker {
                    let m = text_layout(&self.dwrite, format, label, width)?;
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    unsafe {
                        m.GetMetrics(&mut metrics)?;
                    }
                    advance = advance.max(metrics.width + 9. * z);
                    marker = Some((m, x, label.encode_utf16().count() as u32 + 2));
                }
                (x + advance, 0.)
            }
            BlockKind::Code(_) => (16. * z, 16. * z),
            BlockKind::Quote => (24. * z, 10. * z),
            _ => (0., 0.),
        };
        let layout = text_layout(&self.dwrite, format, &b.text, width - inset - right)?;
        if matches!(
            b.kind,
            BlockKind::Paragraph | BlockKind::Bullet | BlockKind::Quote | BlockKind::Heading(_)
        ) && (self.settings.typography.tracking != 1.15
            || b.text
                .chars()
                .any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)))
        {
            use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout1;
            use windows::core::Interface;
            if let Ok(spaced) = layout.cast::<IDWriteTextLayout1>() {
                let gap = if matches!(b.kind, BlockKind::Heading(_)) {
                    0.65
                } else {
                    self.settings.typography.tracking
                };
                unsafe {
                    spaced.SetCharacterSpacing(
                        0.,
                        gap * z,
                        0.,
                        DWRITE_TEXT_RANGE {
                            startPosition: 0,
                            length: b.text.encode_utf16().count() as u32,
                        },
                    )?;
                }
            }
        }
        if b.alignment != CellAlignment::Left {
            unsafe {
                layout.SetTextAlignment(alignment(b.alignment))?;
            }
        }
        if b.kind == BlockKind::Paragraph && b.alignment == CellAlignment::Left {
            indent_first(&layout, &self.settings.typography, z, &b.text)?;
        }
        apply_inline_styles(&layout, b, 0, b.text.encode_utf16().count() as u32, z)?;
        let height = layout_height(&layout)?;
        Ok(Paragraph {
            layout,
            inset,
            height,
            marker,
        })
    }

    pub(super) fn row_layout<'a>(
        &self,
        b: &'a Block,
        widths: &[f32],
    ) -> Result<(Vec<RowCell<'a>>, f32)> {
        let mut cells = Vec::with_capacity(widths.len());
        let (mut x, mut offset, mut tallest) = (0., 0, 0.0f32);
        let mut values = b.text.split('\u{1f}');
        let stacked = widths.len() == 1 && b.table_alignments.len() > 1;
        for col in 0..b.table_alignments.len() {
            let width = widths[if stacked { 0 } else { col }];
            let value = values.next().unwrap_or("");
            let len = value.encode_utf16().count() as u32;
            let pad = (6. * self.zoom).min(width * 0.14);
            let layout = text_layout(&self.dwrite, &self.formats.table, value, width - 2. * pad)?;
            unsafe {
                if !stacked {
                    layout.SetTextAlignment(alignment(b.table_alignments[col]))?;
                }
            }
            apply_inline_styles(&layout, b, offset, len, self.zoom)?;
            let height = layout_height(&layout)?;
            let top = if stacked {
                tallest + 8. * self.zoom
            } else {
                0.
            };
            if stacked {
                tallest += height + 4. * self.zoom;
            } else {
                tallest = tallest.max(height);
            }
            cells.push(RowCell {
                value,
                layout,
                offset,
                x: x + pad,
                width: width - 2. * pad,
                height,
                top,
            });
            offset += len + 1;
            if !stacked {
                x += width;
            }
        }
        let h = tallest + 21. * self.zoom;
        if !stacked {
            for c in &mut cells {
                c.top = (h - c.height) * 0.5 - 2. * self.zoom;
            }
        }
        Ok((cells, h))
    }
    pub(super) fn formula_box(
        &self,
        source: &str,
        width: f32,
    ) -> Result<(Option<Rc<VectorFormula>>, f32, f32)> {
        let formula = self.load_math(source);
        let mut size = 22. * self.zoom;
        let h = if let Some(formula) = &formula {
            let (w, h) = formula.measure(size);
            let fit = ((width - 16.).max(1.) / (w - 8.).max(1.)).min(1.);
            size *= fit;
            (h - 8.) * fit + 8.
        } else {
            layout_height(&text_layout(
                &self.dwrite,
                &self.formats.math,
                source,
                width,
            )?)?
        };
        Ok((formula, size, h + 28. * self.zoom))
    }
}
