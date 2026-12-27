use std::collections::HashMap;

use ratex_font::{FontId, katex_ttf_glyph_char};
use ratex_font_loader::{FontSet, load_fonts_for_items};
use ratex_layout::{LayoutOptions, layout, to_display_list};
use ratex_parser::parser::parse;
use ratex_types::{
    color::Color,
    display_item::{DisplayItem, DisplayList},
    math_style::MathStyle,
    path_command::PathCommand,
};
use ttf_parser::{Face, GlyphId, OutlineBuilder};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_FILL_MODE_ALTERNATE, D2D1_FILL_MODE_WINDING,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_QUADRATIC_BEZIER_SEGMENT, ID2D1Brush, ID2D1DCRenderTarget, ID2D1Factory,
    ID2D1GeometrySink, ID2D1PathGeometry, ID2D1SolidColorBrush,
};
use windows::core::Result as WinResult;
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone)]
pub struct VectorFormula {
    display: DisplayList,
    fonts: FontSet,
}

impl VectorFormula {
    pub fn new(source: &str, dark: bool) -> Result<Self, String> {
        let ast = parse(source.trim()).map_err(|error| format!("公式解析失败：{error}"))?;
        let foreground = if dark {
            Color::rgb(0.90, 0.92, 0.95)
        } else {
            Color::rgb(0.04, 0.06, 0.09)
        };
        let options = LayoutOptions::default()
            .with_style(MathStyle::Display)
            .with_color(foreground);
        let display = to_display_list(&layout(&ast, &options));
        let fonts = load_fonts_for_items("", &display.items)?;
        Ok(Self { display, fonts })
    }

    pub fn measure(&self, font_size: f32) -> (f32, f32) {
        let em = font_size.max(0.01);
        (
            (self.display.width as f32 * em + 8.0).max(1.0),
            (self.display.total_height() as f32 * em + 8.0).max(1.0),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        factory: &ID2D1Factory,
        target: &ID2D1DCRenderTarget,
        glyphs: &mut GeometryCache,
        origin_x: f32,
        origin_y: f32,
        font_size: f32,
    ) -> WinResult<()> {
        let em = font_size.max(0.01);
        let mut brushes = HashMap::<u32, ID2D1SolidColorBrush>::new();
        for item in &self.display.items {
            let color = item_color(item);
            let key = color_key(color);
            if let std::collections::hash_map::Entry::Vacant(entry) = brushes.entry(key) {
                let brush = unsafe { target.CreateSolidColorBrush(&d2d_color(color), None)? };
                entry.insert(brush);
            }
            let brush = &brushes[&key];
            match item {
                DisplayItem::GlyphPath {
                    x,
                    y,
                    scale,
                    font,
                    char_code,
                    ..
                } => {
                    let requested = FontId::parse(font).unwrap_or(FontId::MainRegular);
                    let Some(glyph) =
                        glyphs.get_or_create(factory, &self.fonts, requested, *char_code)?
                    else {
                        continue;
                    };
                    let glyph_scale = em * *scale as f32 / glyph.units_per_em;
                    let local = Matrix3x2 {
                        M11: glyph_scale,
                        M12: 0.0,
                        M21: 0.0,
                        M22: -glyph_scale,
                        M31: origin_x + 4.0 + *x as f32 * em,
                        M32: origin_y + 4.0 + *y as f32 * em,
                    };
                    let mut previous = Matrix3x2::identity();
                    unsafe {
                        target.GetTransform(&mut previous);
                        let transformed = local * previous;
                        target.SetTransform(&transformed);
                        target.FillGeometry(&glyph.geometry, brush, None::<&ID2D1Brush>);
                        target.SetTransform(&previous);
                    }
                }
                DisplayItem::Line {
                    x,
                    y,
                    width,
                    thickness,
                    dashed,
                    ..
                } => {
                    draw_rule(
                        target,
                        brush,
                        origin_x + 4.0 + *x as f32 * em,
                        origin_y + 4.0 + *y as f32 * em,
                        *width as f32 * em,
                        (*thickness as f32 * em).max(0.7),
                        *dashed,
                    );
                }
                DisplayItem::Rect {
                    x,
                    y,
                    width,
                    height,
                    ..
                } => unsafe {
                    target.FillRectangle(
                        &D2D_RECT_F {
                            left: origin_x + 4.0 + *x as f32 * em,
                            top: origin_y + 4.0 + *y as f32 * em,
                            right: origin_x + 4.0 + (*x + *width) as f32 * em,
                            bottom: origin_y + 4.0 + (*y + *height) as f32 * em,
                        },
                        brush,
                    )
                },
                DisplayItem::Path {
                    x,
                    y,
                    commands,
                    fill,
                    ..
                } => {
                    draw_paths(
                        factory,
                        target,
                        brush,
                        commands,
                        *fill,
                        origin_x + 4.0 + *x as f32 * em,
                        origin_y + 4.0 + *y as f32 * em,
                        em,
                    )?;
                }
            }
        }
        Ok(())
    }
}

fn item_color(item: &DisplayItem) -> &Color {
    match item {
        DisplayItem::GlyphPath { color, .. }
        | DisplayItem::Line { color, .. }
        | DisplayItem::Rect { color, .. }
        | DisplayItem::Path { color, .. } => color,
    }
}

fn color_key(color: &Color) -> u32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    channel(color.r) | channel(color.g) << 8 | channel(color.b) << 16 | channel(color.a) << 24
}

fn d2d_color(color: &Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: color.r.clamp(0.0, 1.0),
        g: color.g.clamp(0.0, 1.0),
        b: color.b.clamp(0.0, 1.0),
        a: color.a.clamp(0.0, 1.0),
    }
}

fn draw_rule(
    target: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    x: f32,
    y: f32,
    width: f32,
    thickness: f32,
    dashed: bool,
) {
    let top = y - thickness * 0.5;
    unsafe {
        if dashed {
            let dash = (thickness * 4.0).max(2.0);
            let gap = dash;
            let mut cursor = x;
            while cursor < x + width {
                let segment = dash.min(x + width - cursor);
                target.FillRectangle(
                    &D2D_RECT_F {
                        left: cursor,
                        top,
                        right: cursor + segment,
                        bottom: top + thickness,
                    },
                    brush,
                );
                cursor += dash + gap;
            }
        } else {
            target.FillRectangle(
                &D2D_RECT_F {
                    left: x,
                    top,
                    right: x + width,
                    bottom: top + thickness,
                },
                brush,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_paths(
    factory: &ID2D1Factory,
    target: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    commands: &[PathCommand],
    fill: bool,
    x: f32,
    y: f32,
    em: f32,
) -> WinResult<()> {
    if fill {
        let mut start = 0;
        for index in 1..commands.len() {
            if matches!(commands[index], PathCommand::MoveTo { .. }) {
                draw_path_segment(
                    factory,
                    target,
                    brush,
                    &commands[start..index],
                    true,
                    x,
                    y,
                    em,
                )?;
                start = index;
            }
        }
        draw_path_segment(factory, target, brush, &commands[start..], true, x, y, em)
    } else {
        draw_path_segment(factory, target, brush, commands, false, x, y, em)
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_path_segment(
    factory: &ID2D1Factory,
    target: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    commands: &[PathCommand],
    fill: bool,
    x: f32,
    y: f32,
    em: f32,
) -> WinResult<()> {
    if commands.is_empty() {
        return Ok(());
    }
    let geometry = factory_path(factory)?;
    let sink = unsafe { geometry.Open()? };
    let mut builder = CommandBuilder::new(sink, x, y, em, fill);
    for command in commands {
        builder.command(*command);
    }
    builder.finish()?;
    unsafe {
        if fill {
            target.FillGeometry(&geometry, brush, None::<&ID2D1Brush>);
        } else {
            target.DrawGeometry(&geometry, brush, 1.0, None);
        }
    }
    Ok(())
}

#[derive(Clone)]
struct GlyphGeometry {
    geometry: ID2D1PathGeometry,
    units_per_em: f32,
}

#[derive(Default)]
pub struct GeometryCache {
    glyphs: HashMap<(FontId, u16), GlyphGeometry>,
}

impl GeometryCache {
    fn get_or_create(
        &mut self,
        factory: &ID2D1Factory,
        fonts: &FontSet,
        requested: FontId,
        char_code: u32,
    ) -> WinResult<Option<GlyphGeometry>> {
        let mapped = katex_ttf_glyph_char(requested, char_code);
        let candidates = [
            requested,
            FontId::MainRegular,
            FontId::CjkRegular,
            FontId::CjkFallback,
        ];
        for font_id in candidates {
            let Some(bytes) = fonts.get(&font_id) else {
                continue;
            };
            let face_index = match font_id {
                FontId::CjkRegular => ratex_unicode_font::unicode_font_face_index().unwrap_or(0),
                FontId::CjkFallback => ratex_unicode_font::fallback_font_face_index().unwrap_or(0),
                FontId::EmojiFallback => ratex_unicode_font::emoji_font_face_index().unwrap_or(0),
                _ => 0,
            };
            let Ok(face) = Face::parse(bytes, face_index) else {
                continue;
            };
            let Some(glyph_id) = face.glyph_index(mapped) else {
                continue;
            };
            let key = (font_id, glyph_id.0);
            if let Some(cached) = self.glyphs.get(&key) {
                return Ok(Some(cached.clone()));
            }
            if let Some(created) = create_glyph_geometry(factory, &face, glyph_id)? {
                self.glyphs.insert(key, created.clone());
                return Ok(Some(created));
            }
        }
        Ok(None)
    }
}

fn create_glyph_geometry(
    factory: &ID2D1Factory,
    face: &Face<'_>,
    glyph_id: GlyphId,
) -> WinResult<Option<GlyphGeometry>> {
    let geometry = factory_path(factory)?;
    let sink = unsafe { geometry.Open()? };
    let mut builder = GlyphBuilder::new(sink);
    if face.outline_glyph(glyph_id, &mut builder).is_none() {
        return Ok(None);
    }
    builder.finish()?;
    Ok(Some(GlyphGeometry {
        geometry,
        units_per_em: face.units_per_em() as f32,
    }))
}

fn factory_path(factory: &ID2D1Factory) -> WinResult<ID2D1PathGeometry> {
    unsafe { factory.CreatePathGeometry() }
}

struct GlyphBuilder {
    sink: ID2D1GeometrySink,
    open: bool,
}

impl GlyphBuilder {
    fn new(sink: ID2D1GeometrySink) -> Self {
        unsafe { sink.SetFillMode(D2D1_FILL_MODE_WINDING) };
        Self { sink, open: false }
    }

    fn finish(mut self) -> WinResult<()> {
        if self.open {
            unsafe { self.sink.EndFigure(D2D1_FIGURE_END_CLOSED) };
            self.open = false;
        }
        unsafe { self.sink.Close() }
    }
}

impl OutlineBuilder for GlyphBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.open {
            unsafe { self.sink.EndFigure(D2D1_FIGURE_END_CLOSED) };
        }
        unsafe {
            self.sink
                .BeginFigure(Vector2 { X: x, Y: y }, D2D1_FIGURE_BEGIN_FILLED)
        };
        self.open = true;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        unsafe { self.sink.AddLine(Vector2 { X: x, Y: y }) };
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let segment = D2D1_QUADRATIC_BEZIER_SEGMENT {
            point1: Vector2 { X: x1, Y: y1 },
            point2: Vector2 { X: x, Y: y },
        };
        unsafe { self.sink.AddQuadraticBezier(&segment) };
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let segment = D2D1_BEZIER_SEGMENT {
            point1: Vector2 { X: x1, Y: y1 },
            point2: Vector2 { X: x2, Y: y2 },
            point3: Vector2 { X: x, Y: y },
        };
        unsafe { self.sink.AddBezier(&segment) };
    }

    fn close(&mut self) {
        if self.open {
            unsafe { self.sink.EndFigure(D2D1_FIGURE_END_CLOSED) };
            self.open = false;
        }
    }
}

struct CommandBuilder {
    sink: ID2D1GeometrySink,
    origin_x: f32,
    origin_y: f32,
    scale: f32,
    filled: bool,
    open: bool,
}

impl CommandBuilder {
    fn new(
        sink: ID2D1GeometrySink,
        origin_x: f32,
        origin_y: f32,
        scale: f32,
        filled: bool,
    ) -> Self {
        unsafe { sink.SetFillMode(D2D1_FILL_MODE_ALTERNATE) };
        Self {
            sink,
            origin_x,
            origin_y,
            scale,
            filled,
            open: false,
        }
    }

    fn point(&self, x: f64, y: f64) -> Vector2 {
        Vector2 {
            X: self.origin_x + x as f32 * self.scale,
            Y: self.origin_y + y as f32 * self.scale,
        }
    }

    fn command(&mut self, command: PathCommand) {
        match command {
            PathCommand::MoveTo { x, y } => {
                if self.open {
                    unsafe { self.sink.EndFigure(D2D1_FIGURE_END_CLOSED) };
                }
                unsafe {
                    self.sink
                        .BeginFigure(self.point(x, y), D2D1_FIGURE_BEGIN_FILLED)
                };
                self.open = true;
            }
            PathCommand::LineTo { x, y } => unsafe { self.sink.AddLine(self.point(x, y)) },
            PathCommand::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                let segment = D2D1_BEZIER_SEGMENT {
                    point1: self.point(x1, y1),
                    point2: self.point(x2, y2),
                    point3: self.point(x, y),
                };
                unsafe { self.sink.AddBezier(&segment) };
            }
            PathCommand::QuadTo { x1, y1, x, y } => {
                let segment = D2D1_QUADRATIC_BEZIER_SEGMENT {
                    point1: self.point(x1, y1),
                    point2: self.point(x, y),
                };
                unsafe { self.sink.AddQuadraticBezier(&segment) };
            }
            PathCommand::Close => {
                if self.open {
                    unsafe { self.sink.EndFigure(D2D1_FIGURE_END_CLOSED) };
                    self.open = false;
                }
            }
        }
    }

    fn finish(mut self) -> WinResult<()> {
        if self.open {
            unsafe {
                self.sink.EndFigure(if self.filled {
                    D2D1_FIGURE_END_CLOSED
                } else {
                    windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN
                })
            };
            self.open = false;
        }
        unsafe { self.sink.Close() }
    }
}
