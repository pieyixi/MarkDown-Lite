use super::*;
use air::{fill, rect};
// Paint only this app's RichEdit client, once, into a temporary in-memory bitmap.
// The native child itself cannot be composited underneath the Direct2D panel.
pub(super) fn editor_backdrop(t: &ID2D1DCRenderTarget, edit: HWND) -> Option<ID2D1Bitmap> {
    use windows::Win32::Graphics::{
        Direct2D::{Common::D2D_SIZE_U, D2D1_BITMAP_PROPERTIES},
        Gdi::*,
    };
    unsafe {
        let mut r = RECT::default();
        GetClientRect(edit, &mut r).ok()?;
        if r.right <= 0 || r.bottom <= 0 || i64::from(r.right) * i64::from(r.bottom) > 10_000_000 {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: r.right,
                biHeight: -r.bottom,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let dib = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let dc = CreateCompatibleDC(None);
        let result = if !dc.is_invalid() && !bits.is_null() {
            let original = SelectObject(dc, dib.into());
            let bitmap = if original.is_invalid() {
                None
            } else {
                SendMessageW(
                    edit,
                    WM_PRINTCLIENT,
                    Some(WPARAM(dc.0 as usize)),
                    Some(LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize)),
                );
                let _ = GdiFlush();
                let size = D2D_SIZE_U {
                    width: r.right as u32,
                    height: r.bottom as u32,
                };
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: t.GetPixelFormat(),
                    dpiX: 96.,
                    dpiY: 96.,
                };
                let _ = SelectObject(dc, original);
                t.CreateBitmap(size, Some(bits), size.width * 4, &props)
                    .ok()
            };
            bitmap
        } else {
            None
        };
        if !dc.is_invalid() {
            let _ = DeleteDC(dc);
        }
        let _ = DeleteObject(dib.into());
        result
    }
}
// Fade the surface as one group; hit targets never move during transitions.
pub(super) fn fade(
    t: &ID2D1DCRenderTarget,
    bounds: D2D_RECT_F,
    k: f32,
    draw: impl FnOnce() -> Result<()>,
) -> Result<()> {
    use windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS;
    if k >= 1. {
        return draw();
    }
    if k <= 0. {
        return Ok(());
    }
    let Ok(layer) = (unsafe { t.CreateLayer(None) }) else {
        return draw();
    };
    let params = D2D1_LAYER_PARAMETERS {
        contentBounds: bounds,
        opacity: k,
        ..Default::default()
    };
    unsafe { t.PushLayer(&params, &layer) }
    let result = draw();
    unsafe { t.PopLayer() }
    result
}

fn preset(style: &Typography, i: u8) -> Typography {
    let mut out = Typography {
        body: style.body.clone(),
        indent: style.indent,
        heading: style.heading.clone(),
        editor: style.editor.clone(),
        edit_size: style.edit_size,
        edit_padding: style.edit_padding,
        edit_leading: style.edit_leading,
        ..Default::default()
    };
    match i {
        1 => {
            out.size = 17.;
            out.leading = 1.5;
            out.tracking = 0.;
            out.paragraph = 10.;
            out.width = 940.;
        }
        2 => {
            out.size = 22.;
            out.leading = 1.85;
            out.tracking = 1.;
            out.paragraph = 22.;
            out.width = 860.;
        }
        _ => (),
    }
    out
}
const NAMES: [&str; 4] = ["常规", "阅读排版", "编辑", "快捷键"];
const SPECS: [(&str, f32, f32, f32); 8] = [
    ("字号", 12., 36., 1.),
    ("编辑字号", 12., 36., 1.),
    ("字间距", -0.5, 4., 0.1),
    ("行间距", 1.2, 2.4, 0.05),
    ("段间距", 0., 36., 1.),
    ("正文宽度", 560., 1400., 20.),
    ("四边留白", 0., 80., 1.),
    ("编辑行距", 1., 2., 0.05),
];
fn value(s: &Typography, n: u8) -> f32 {
    [
        s.size,
        s.edit_size,
        s.tracking,
        s.leading,
        s.paragraph,
        s.width,
        s.edit_padding,
        s.edit_leading,
    ][n as usize]
}
fn rail(r: D2D_RECT_F) -> f32 {
    (r.right - r.left) * 0.196
}
fn column(r: D2D_RECT_F) -> (f32, f32) {
    let margin = (r.right - r.left) * 0.033;
    (r.left + rail(r) + margin, r.right - margin)
}
fn row_y(r: D2D_RECT_F, n: u8) -> f32 {
    if n == 7 {
        return r.top + (r.bottom - r.top) * 0.46;
    }
    if n == 6 {
        return r.top + (r.bottom - r.top) * 0.38;
    }
    if n == 1 {
        return r.top + (r.bottom - r.top) * 0.30;
    }
    let row = if n < 2 { 0 } else { n - 1 };
    r.top + (r.bottom - r.top) * (0.377 + row as f32 * 0.065)
}
pub(super) fn area(r: D2D_RECT_F, c: ControlId) -> D2D_RECT_F {
    let (a, b) = column(r);
    let h = r.bottom - r.top;
    match c {
        ControlId::SettingsTab(i) => rect(
            r.left + 9.,
            r.top + 0.139 * h + i as f32 * 0.083 * h,
            rail(r) - 17.,
            0.072 * h,
        ),
        ControlId::SettingsRow(i) => rect(a, r.top + 88. + 68. * i as f32, b - a, 58.),
        ControlId::SettingsClose => rect(r.right - 48., r.top + 10., 38., 36.),
        ControlId::Slide(n) => rect(
            a + 92.,
            row_y(r, n) - 14.,
            b - a - if n == 5 { 322. } else { 238. },
            28.,
        ),
        ControlId::Type(i) => match i {
            0..=2 => rect(a + i as f32 * 82., r.top + h * 0.145, 82., 33.),
            5 => rect(a + 92., r.top + h * 0.20 - 17., b - a - 92., 34.),
            3..=4 => {
                let left = if i == 4 { (a + b) * 0.5 + 10. } else { a };
                rect(
                    left + 76.,
                    r.top + h * 0.265 - 17.,
                    (b - a) * 0.5 - 87.,
                    34.,
                )
            }
            23..=26 => rect(
                b - 31.,
                row_y(r, 6 + (i - 23) / 2) - 16. + if i % 2 == 1 { 16. } else { 0. },
                31.,
                16.,
            ),
            6..=17 => rect(
                b - 31.,
                row_y(r, (i - 6) / 2) - 16. + if i % 2 == 0 { 16. } else { 0. },
                31.,
                16.,
            ),
            18 => rect(b - 90., r.bottom - 56., 90., 34.),
            19 => rect(b - 194., r.bottom - 56., 88., 34.),
            21 => rect(b - 216., row_y(r, 5) - 15., 76., 30.),
            22 => rect(b - 166., r.top + h * 0.145, 166., 33.),
            _ => rect(0., 0., 0., 0.),
        },
        _ => rect(0., 0., 0., 0.),
    }
}
pub(super) fn controls(page: u8) -> Vec<ControlId> {
    let mut v: Vec<_> = (0..4).map(ControlId::SettingsTab).collect();
    match page {
        0 => v.extend((0..4).map(ControlId::SettingsRow)),
        1 => v.extend(
            [0, 1, 2, 22, 3, 4, 6, 7, 10, 11, 12, 13, 14, 15, 21, 16, 17].map(ControlId::Type),
        ),
        2 => v.extend([5, 8, 9, 23, 24, 25, 26].map(ControlId::Type)),
        _ => (),
    }
    v.extend([
        ControlId::Type(19),
        ControlId::Type(18),
        ControlId::SettingsClose,
    ]);
    v
}
pub(super) fn hit(r: D2D_RECT_F, x: f32, y: f32, page: u8) -> Option<ControlId> {
    if page == 1 || page == 2 {
        for n in 0..8 {
            if matches!(n, 1 | 6 | 7) == (page == 2)
                && point_in_rect(x, y, area(r, ControlId::Slide(n)))
            {
                return Some(ControlId::Slide(n));
            }
        }
    }
    controls(page)
        .into_iter()
        .find(|c| point_in_rect(x, y, area(r, *c)))
}
impl AppState {
    pub(super) fn move_slider(&mut self, n: u8, x: f32, r: D2D_RECT_F) {
        if let Some(s) = &mut self.desk.style {
            let track = area(r, ControlId::Slide(n));
            let t = ((x - track.left) / (track.right - track.left)).clamp(0., 1.);
            let (_, min, max, step) = SPECS[n as usize];
            let v = (((min + t * (max - min)) / step).round() * step * 100.).round() / 100.;
            match n {
                0 => s.size = v,
                1 => s.edit_size = v,
                6 => s.edit_padding = v,
                7 => s.edit_leading = v,
                2 => s.tracking = v,
                3 => s.leading = v,
                4 => s.paragraph = v,
                _ => s.width = v,
            }
            s.sanitize();
        }
    }
    pub(super) fn start_type(&mut self) {
        unsafe { self.open_settings() }
        self.settings_page = 1;
    }
    pub(super) fn edit_type(&mut self, i: u8) {
        let Some(s) = self.desk.style.as_mut() else {
            return;
        };
        match i {
            0..=2 => *s = preset(s, i),
            3..=5 => {
                if self.desk.fonts.expanded(i) {
                    self.desk.fonts.close()
                } else {
                    self.desk.fonts.open(&self.dwrite, i, s)
                }
            }
            25 | 26 => {
                s.edit_leading += if i == 25 { -0.05 } else { 0.05 };
                s.sanitize();
            }
            23 | 24 => {
                s.edit_padding += if i == 23 { -1. } else { 1. };
                s.sanitize();
            }
            6..=17 => {
                let by = if i % 2 == 0 { -1. } else { 1. };
                match (i - 6) / 2 {
                    0 => s.size = (s.size + by).round(),
                    1 => s.edit_size += by,
                    2 => s.tracking = ((s.tracking + by * 0.1) * 100.).round() / 100.,
                    3 => s.leading = ((s.leading + by * 0.05) * 20.).round() / 20.,
                    4 => s.paragraph += by,
                    _ => {
                        s.width = if s.width == 0. {
                            self.desk.fixed_width
                        } else {
                            (s.width / 20.).round() * 20. + by * 20.
                        }
                    }
                }
                s.sanitize();
            }
            18 => {
                if let Ok(f) = Formats::new(&self.dwrite, self.zoom, self.desk.toggles[3], s) {
                    let old = &self.settings.typography;
                    let editor_changed = old.editor != s.editor
                        || old.edit_size != s.edit_size
                        || old.edit_leading != s.edit_leading;
                    if old.indent != s.indent
                        || old.body != s.body
                        || old.heading != s.heading
                        || [0, 2, 3, 4, 5]
                            .iter()
                            .any(|&n| value(old, n) != value(s, n))
                        || self.settings.code_wrap != self.desk.toggles[3]
                    {
                        self.desk.generation += 1;
                        self.formats = f;
                    }
                    self.settings.typography = s.clone();
                    let [dark, restore, remember, wrap] = self.desk.toggles;
                    self.dark = dark;
                    self.settings.dark = dark;
                    self.settings.restore_session = restore;
                    self.settings.remember_positions = remember;
                    self.settings.code_wrap = wrap;
                    if !remember {
                        self.settings.positions.clear();
                        self.settings.anchors.clear();
                    }
                    unsafe { update_dwm_theme(self.hwnd, dark) }
                    self.refresh_theme();
                    if editor_changed && !self.edit_font.is_invalid() {
                        unsafe { self.rebuild_edit_font() }
                    }
                    self.resize_source();
                    self.persist_settings();
                    unsafe { self.close_settings() }
                } else {
                    unsafe { self.show_toast("无法使用该字体") }
                }
            }
            22 => s.indent = !s.indent,
            21 => {
                if s.width == 0. {
                    s.width = self.desk.fixed_width.max(560.)
                } else {
                    self.desk.fixed_width = s.width;
                    s.width = 0.
                }
            }
            _ => unsafe { self.close_settings() },
        }
    }
    pub(super) fn draw_preferences(
        &self,
        t: &ID2D1DCRenderTarget,
        r: D2D_RECT_F,
        progress: f32,
        w: f32,
        h: f32,
    ) -> Result<()> {
        let Some(s) = self.desk.style.as_ref() else {
            return Ok(());
        };
        let p = Palette::for_dark(self.dark);
        let page = self.settings_page;
        let ink = brush(t, p.text)?;
        let muted = brush(t, p.muted)?;
        let accent = brush(t, p.accent)?;
        let border = brush(t, if self.dark { 0x404d61 } else { 0xD6D9E1 })?;
        let paper = brush(t, p.paper)?;
        let tint = brush(t, p.active_tab)?;
        let white = brush(t, 0xffffff)?;
        let nav = brush(t, if self.dark { 0x121B26 } else { 0xF6F7FA })?;
        let (a, b) = column(r);
        let high = r.bottom - r.top;
        let font = &self.formats.nav;
        let icon = create_format(&self.dwrite, "Segoe MDL2 Assets", 17., false, 24., false)?;
        let label = |v: &str, x, y, len| {
            draw_single_line_ellipsis(&self.dwrite, t, font, &ink, v, x, y - 12., len, 25.)
        };
        let feedback = |c| {
            let q = area(r, c);
            self.feedback(t, q, c, false)?;
            if self.interaction.keyboard_focus == Some(c)
                || matches!(c,ControlId::Type(i) if self.desk.fonts.expanded(i))
            {
                unsafe {
                    t.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: q,
                            radiusX: 6.,
                            radiusY: 6.,
                        },
                        &accent,
                        1.,
                        None,
                    )
                }
            }
            Ok::<(), Error>(())
        };
        let field = |q: D2D_RECT_F| {
            fill(t, &border, q, 6.);
            fill(
                t,
                &paper,
                rect(
                    q.left + 1.,
                    q.top + 1.,
                    q.right - q.left - 2.,
                    q.bottom - q.top - 2.,
                ),
                5.,
            );
        };
        fill(
            t,
            &brush_with_alpha(
                t,
                if self.dark { 0x040810 } else { 0x354061 },
                if self.dark {
                    0.40 * progress
                } else {
                    0.14 * progress
                },
            )?,
            rect(0., 0., w, h),
            0.,
        );
        let bounds = rect(
            r.left - 18.,
            r.top - 18.,
            r.right - r.left + 36.,
            high + 44.,
        );
        fade(t, bounds, progress, || {
            for i in 1..=16 {
                let d = i as f32;
                let alpha = if i == 1 {
                    0.095
                } else {
                    0.016 * (1. - d / 17.)
                };
                fill(
                    t,
                    &brush_with_alpha(t, 0x121E38, alpha * progress)?,
                    rect(
                        r.left - d,
                        r.top - d * 0.57,
                        r.right - r.left + 2. * d,
                        high + d * 2.,
                    ),
                    14. + d,
                );
            }
            if self.dark {
                fill(
                    t,
                    &brush(t, 0x35465A)?,
                    rect(r.left - 1., r.top - 1., r.right - r.left + 2., high + 2.),
                    15.,
                );
            }
            fill(t, &paper, r, 14.);
            fill(t, &nav, rect(r.left, r.top, rail(r), high), 14.);
            fill(t, &nav, rect(r.left + rail(r) - 16., r.top, 16., high), 0.);
            fill(
                t,
                &brush(t, p.border)?,
                rect(r.left + rail(r), r.top, 1., high),
                0.,
            );
            let heading = create_format(&self.dwrite, "Microsoft YaHei UI", 23., true, 32., false)?;
            for (x, title) in [(r.left + 21., "设置"), (a, NAMES[page as usize])] {
                draw_text(
                    &self.dwrite,
                    t,
                    &heading,
                    &ink,
                    title,
                    x,
                    r.top + 0.066 * high - 16.,
                    200.,
                )?;
            }
            let pos = self
                .settings_tab_animation
                .map_or(page as f32, |m| m.value(Instant::now()));
            let mut active = area(r, ControlId::SettingsTab(0));
            active.top += pos * high * 0.083;
            active.bottom += pos * high * 0.083;
            fill(t, &tint, active, 7.);
            for (i, v) in NAMES.iter().enumerate() {
                let c = ControlId::SettingsTab(i as u8);
                let q = area(r, c);
                feedback(c)?;
                let sym = ["\u{e713}", "Aa", "\u{e70f}", "\u{e765}"][i];
                let x = q.left + if rail(r) < 150. { 4. } else { 12. };
                draw_text_centered(
                    &self.dwrite,
                    t,
                    if i == 1 { font } else { &icon },
                    &ink,
                    sym,
                    rect(x, q.top, 25., q.bottom - q.top),
                )?;
                label(v, x + 32., (q.top + q.bottom) * 0.5, q.right - x - 33.)?;
            }
            draw_text(
                &self.dwrite,
                t,
                &self.formats.ui,
                &muted,
                "MarkDown 1.4.4",
                r.left + 18.,
                r.bottom - 44.,
                110.,
            )?;
            fill(t, &border, rect(a, r.top + high * 0.117, b - a, 1.), 0.);
            feedback(ControlId::SettingsClose)?;
            draw_close_icon(t, &ink, area(r, ControlId::SettingsClose), false);
            if page == 0 {
                for (i, name) in [
                    "夜间主题",
                    "启动时恢复上次标签",
                    "记住每个文档的阅读位置",
                    "代码块自动换行",
                ]
                .iter()
                .enumerate()
                {
                    let c = ControlId::SettingsRow(i);
                    let q = area(r, c);
                    feedback(c)?;
                    let y = q.top + 29.;
                    chrome::setting_icon(t, &muted, i, a + 12., y);
                    label(name, a + 42., y, b - a - 114.)?;
                    fill(t, &border, rect(a, q.bottom + 3., b - a, 1.), 0.);
                    let mut k = if self.desk.toggles[i] { 1. } else { 0. };
                    if self.animations_enabled
                        && let Some((row, time)) = self.settings_animation
                        && row == i
                    {
                        let f = (time.elapsed().as_secs_f32() / 0.16).min(1.);
                        k = if k > 0. {
                            1. - (1. - f).powi(2)
                        } else {
                            (1. - f).powi(2)
                        };
                    }
                    fill(
                        t,
                        &brush(
                            t,
                            lerp_rgb(if self.dark { 0x475369 } else { 0xC7CCD6 }, p.accent, k),
                        )?,
                        rect(b - 57., y - 12., 44., 24.),
                        12.,
                    );
                    air::dot(t, &white, b - 45. + k * 20., y, 9.);
                }
            } else if page == 3 {
                let keys = SHORTCUTS;
                let rows = keys.len().div_ceil(2);
                let col = (b - a) / 2.;
                let step = (high * 0.875 - 76.) / rows as f32;
                for (i, (key, name)) in keys.iter().enumerate() {
                    let x = a + col * (i / rows) as f32;
                    let y = r.top + high * 0.13 + (i % rows) as f32 * step;
                    draw_single_line_ellipsis(
                        &self.dwrite,
                        t,
                        &self.formats.ui,
                        &accent,
                        key,
                        x,
                        y + step * 0.5 - 10.,
                        99.,
                        22.,
                    )?;
                    draw_single_line_ellipsis(
                        &self.dwrite,
                        t,
                        &self.formats.ui,
                        &ink,
                        name,
                        x + 101.,
                        y + step * 0.5 - 10.,
                        col - 105.,
                        22.,
                    )?;
                }
            } else {
                if page == 1 {
                    let first = area(r, ControlId::Type(0));
                    let id = ControlId::Type(22);
                    let q = area(r, id);
                    let y = q.top + 16.5;
                    feedback(id)?;
                    label("段首缩进两字", q.left + 7., y, 107.)?;
                    let anim = if self.animations_enabled {
                        self.control_feedback_amount(id)
                    } else {
                        0.
                    };
                    let k = if s.indent { 1. - anim } else { anim };
                    fill(
                        t,
                        &brush(
                            t,
                            lerp_rgb(if self.dark { 0x475369 } else { 0xC7CCD6 }, p.accent, k),
                        )?,
                        rect(b - 43., y - 11., 40., 22.),
                        11.,
                    );
                    air::dot(t, &white, b - 32. + 18. * k, y, 8.);
                    field(rect(first.left, first.top, 246., 33.));
                    for dx in [82., 164.] {
                        fill(
                            t,
                            &border,
                            rect(first.left + dx, first.top + 5., 1., 23.),
                            0.,
                        )
                    }
                    for (i, v) in ["默认", "紧凑", "舒适"].iter().enumerate() {
                        let c = ControlId::Type(i as u8);
                        let q = area(r, c);
                        let preset = *s == preset(s, i as u8);
                        if preset {
                            fill(t, &brush_with_alpha(t, p.accent, 0.28)?, q, 6.);
                            fill(t, &tint, rect(q.left + 1., q.top + 1., 80., 31.), 5.);
                        }
                        feedback(c)?;
                        draw_text_centered(
                            &self.dwrite,
                            t,
                            font,
                            if preset { &accent } else { &ink },
                            v,
                            q,
                        )?;
                    }
                }
                let fonts = if page == 1 {
                    vec![
                        (3, "正文字体", s.body.as_str()),
                        (4, "标题字体", s.heading.as_str()),
                    ]
                } else {
                    vec![(5, "编辑字体", s.editor.as_str())]
                };
                for (i, v, name) in fonts {
                    let c = ControlId::Type(i);
                    let q = area(r, c);
                    let y = q.top + 17.;
                    label(v, if i == 5 { a } else { q.left - 76. }, y, 74.)?;
                    field(q);
                    feedback(c)?;
                    draw_single_line_ellipsis(
                        &self.dwrite,
                        t,
                        font,
                        &ink,
                        self.desk.fonts.label(name),
                        q.left + 12.,
                        y - 12.,
                        q.right - q.left - 38.,
                        24.,
                    )?;
                    let open = self.desk.fonts.expanded(i);
                    let dy = if open { -2. } else { 2. };
                    for dx in [-4.5, 4.5] {
                        air::line(
                            t,
                            if open { &accent } else { &muted },
                            q.right - 16. + dx,
                            y - dy,
                            q.right - 16.,
                            y + dy,
                            1.4,
                        );
                    }
                }
                for ratio in if page == 1 {
                    vec![0.325, 0.692]
                } else {
                    vec![0.515]
                } {
                    fill(t, &border, rect(a, r.top + high * ratio, b - a, 1.), 0.);
                }
                for n in 0..8u8 {
                    if (page == 2) != matches!(n, 1 | 6 | 7) {
                        continue;
                    }
                    let (name, lo, hi, _) = SPECS[n as usize];
                    let q = area(r, ControlId::Slide(n));
                    let y = row_y(r, n);
                    label(name, a, y, 80.)?;
                    let v = value(s, n);
                    let thumb_value = if n == 5 && v == 0. {
                        self.desk.fixed_width
                    } else {
                        v
                    };
                    let extent =
                        ((thumb_value - lo) / (hi - lo)).clamp(0., 1.) * (q.right - q.left);
                    fill(t, &border, rect(q.left, y - 2., q.right - q.left, 4.), 2.);
                    if extent > 0. {
                        if n != 5 || v != 0. {
                            fill(t, &accent, rect(q.left, y - 2., extent, 4.), 2.)
                        }
                    }
                    let hover = self.control_hover_amount(ControlId::Slide(n));
                    let dragging = self.desk.slider == Some(n);
                    let radius = if dragging { 8.5 } else { 7.5 + hover * 0.6 };
                    if dragging || hover > 0. {
                        air::dot(
                            t,
                            &brush_with_alpha(
                                t,
                                p.accent,
                                if dragging { 0.16 } else { 0.095 * hover },
                            )?,
                            q.left + extent,
                            y,
                            13.,
                        );
                    }
                    air::dot(
                        t,
                        if n == 5 && v == 0. { &muted } else { &accent },
                        q.left + extent,
                        y,
                        radius,
                    );
                    air::dot(t, &paper, q.left + extent, y, radius - 1.7);
                    field(rect(b - 112., y - 15., 112., 30.));
                    if n == 5 {
                        let auto = ControlId::Type(21);
                        let q = area(r, auto);
                        feedback(auto)?;
                        let color = if s.width == 0. { &accent } else { &muted };
                        fill(t, color, rect(q.left + 5., y - 7., 14., 14.), 4.);
                        if s.width != 0. {
                            fill(t, &paper, rect(q.left + 6., y - 6., 12., 12.), 3.)
                        } else {
                            air::line(t, &white, q.left + 8., y, q.left + 11., y + 3., 1.5);
                            air::line(t, &white, q.left + 11., y + 3., q.left + 16., y - 3., 1.5);
                        }
                        draw_single_line_ellipsis(
                            &self.dwrite,
                            t,
                            &self.formats.ui,
                            color,
                            "自适应",
                            q.left + 25.,
                            y - 10.,
                            48.,
                            20.,
                        )?;
                    }
                    let display = if n == 5 && v == 0. {
                        "自动".to_owned()
                    } else if n == 3 || n == 7 {
                        format!("{} 倍", (v * 100.).round() / 100.)
                    } else {
                        format!("{v} px")
                    };
                    draw_single_line_ellipsis(
                        &self.dwrite,
                        t,
                        font,
                        &ink,
                        &display,
                        b - 100.,
                        y - 12.,
                        74.,
                        24.,
                    )?;
                    for j in 0..2 {
                        let c = ControlId::Type(if n >= 6 {
                            23 + 2 * (n - 6) + j
                        } else {
                            6 + 2 * n + j
                        });
                        feedback(c)?;
                        let sign = if j == 0 { 1. } else { -1. };
                        for dx in [-3., 3.] {
                            air::line(
                                t,
                                &muted,
                                b - 16. + dx,
                                y + sign * 4.,
                                b - 16.,
                                y + sign * 7.,
                                1.45,
                            );
                        }
                    }
                }
                let sample = if page == 1 {
                    rect(a, r.top + high * 0.718, b - a, high * 0.139)
                } else {
                    rect(a, r.top + high * 0.538, b - a, high * 0.317)
                };
                fill(
                    t,
                    &brush(t, if self.dark { 0x1E2D3F } else { 0xF3F4FB })?,
                    sample,
                    8.,
                );
                let family = if s.heading.is_empty() {
                    default_heading(&self.dwrite)
                } else if s.heading == "@body" {
                    &s.body
                } else {
                    &s.heading
                };
                let z = ((sample.bottom - sample.top - 12.)
                    / (s.size * (1.35 + s.leading) + s.paragraph * 0.35))
                    .min(1.);
                let title = create_format(
                    &self.dwrite,
                    family,
                    1.16 * s.size * z,
                    true,
                    s.size * z * 1.35,
                    false,
                )?;
                let font = if page == 1 {
                    body_format(&self.dwrite, s, z)?
                } else {
                    create_format(
                        &self.dwrite,
                        &s.editor,
                        s.edit_size,
                        false,
                        s.edit_size * 1.2 * s.edit_leading,
                        false,
                    )?
                };
                let msg = if page == 1 {
                    if (s.size + s.tracking) * z * (if s.indent { 19. } else { 17. }) > b - a - 36.
                    {
                        "阳光穿过树梢，落在书店前。"
                    } else {
                        "阳光穿过树梢，在街角的书店前停留。"
                    }
                } else {
                    if b - a > 590. || s.edit_size <= 25. {
                        "## 清晨的城市\n- **时间** 07:30\n- **地点** 街角书店"
                    } else {
                        "## 清晨的城市\n- 时间 07:30\n- 地点 街角书店"
                    }
                };
                let pad = if page == 1 { 18. } else { s.edit_padding };
                let layout = text_layout(&self.dwrite, &font, msg, b - a - 2. * pad)?;
                use windows::core::Interface;
                if page == 1
                    && let Ok(l) =
                        layout.cast::<windows::Win32::Graphics::DirectWrite::IDWriteTextLayout1>()
                {
                    unsafe {
                        l.SetCharacterSpacing(
                            0.,
                            s.tracking * z,
                            0.,
                            DWRITE_TEXT_RANGE {
                                startPosition: 0,
                                length: msg.encode_utf16().count() as u32,
                            },
                        )?
                    }
                }
                if page == 1 {
                    reading::indent_first(&layout, s, z, msg)?;
                }
                let y = sample.top
                    + ((sample.bottom - sample.top)
                        - (s.size * (1.35 + s.leading) + s.paragraph * 0.35) * z)
                        * 0.5;
                if page == 1 {
                    draw_text(
                        &self.dwrite,
                        t,
                        &title,
                        &ink,
                        "清晨的城市",
                        a + 18.,
                        y,
                        b - a - 36.,
                    )?;
                }
                unsafe {
                    t.PushAxisAlignedClip(&sample, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    t.DrawTextLayout(
                        Vector2 {
                            X: a + pad,
                            Y: if page == 1 {
                                y + (1.35 * s.size + s.paragraph * 0.35) * z
                            } else {
                                sample.top + pad
                            },
                        },
                        &layout,
                        &ink,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                    t.PopAxisAlignedClip();
                }
            }
            for (id, v) in [(19, "取消"), (18, "应用")] {
                let c = ControlId::Type(id);
                let q = area(r, c);
                if id == 18 {
                    let over = if self.interaction.pressed == Some(c) {
                        0.23
                    } else {
                        0.09 * self.control_hover_amount(c)
                    };
                    fill(
                        t,
                        &brush(
                            t,
                            lerp_rgb(p.accent, if self.dark { 0xffffff } else { 0x111547 }, over),
                        )?,
                        q,
                        7.,
                    )
                } else {
                    field(q)
                }
                feedback(c)?;
                draw_text_centered(
                    &self.dwrite,
                    t,
                    font,
                    if id == 18 {
                        if self.dark { &paper } else { &white }
                    } else {
                        &ink
                    },
                    v,
                    q,
                )?;
            }
            let opacity = if self.animations_enabled {
                self.desk.fonts.opacity()
            } else {
                1.
            };
            fade(t, r, opacity, || self.draw_font_list(t, r, s))
        })
    }
}
const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+N", "新建文档"),
    ("Ctrl+O", "打开文件"),
    ("Ctrl+W", "关闭当前标签"),
    ("Ctrl+E", "预览 / 编辑切换"),
    ("Ctrl+S", "保存当前文档"),
    ("Ctrl+Shift+S", "另存为"),
    ("Ctrl+Z", "撤销编辑"),
    ("Ctrl+Y", "重做编辑"),
    ("Ctrl+F", "查找当前内容"),
    ("Ctrl+L", "切换明暗主题"),
    ("Ctrl+,", "打开设置"),
    ("Ctrl+0", "恢复 100% 缩放"),
    ("Ctrl+Tab", "切换下一个标签"),
    ("Ctrl+Shift+Tab", "切换上一个标签"),
    ("Ctrl+A", "全选当前文档"),
    ("Ctrl+C", "复制预览选中文本"),
    ("Ctrl+滚轮", "缩放正文"),
    ("Enter", "下一个搜索结果"),
    ("Shift+Enter", "上一个搜索结果"),
    ("Shift+滚轮", "横向浏览代码"),
    ("Esc", "关闭当前浮层"),
    ("PgUp / PgDn", "整页滚动"),
    ("Ctrl+H", "查找替换"),
    ("F11", "专注阅读"),
    ("Alt+← / →", "后退 / 前进"),
    ("Ctrl+Shift+Z", "重做编辑"),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spacing_presets_preserve_all_fonts() {
        let style = Typography {
            indent: true,
            body: "SimSun".into(),
            heading: "@body".into(),
            editor: "Consolas".into(),
            edit_size: 28.,
            edit_padding: 47.,
            ..Default::default()
        };
        for n in 0..3 {
            let updated = preset(&style, n);
            assert!(updated.indent);
            assert_eq!(updated.body, style.body);
            assert_eq!(updated.heading, style.heading);
            assert_eq!(updated.editor, style.editor);
            assert_eq!(updated.edit_size, style.edit_size);
            assert_eq!(updated.edit_padding, 47.);
        }
    }
    #[test]
    fn preference_controls_are_reachable_and_disjoint() {
        for (w, h) in [(680., 600.), (1100., 820.), (1920., 1080.)] {
            let panel = settings_panel_rect(w, h);
            for page in 0..4 {
                for c in controls(page) {
                    let q = area(panel, c);
                    assert!(
                        q.left >= panel.left
                            && q.right <= panel.right
                            && q.top >= panel.top
                            && q.bottom <= panel.bottom
                    );
                    assert_eq!(
                        hit(
                            panel,
                            (q.left + q.right) / 2.,
                            (q.top + q.bottom) / 2.,
                            page
                        ),
                        Some(c)
                    );
                }
            }
        }
    }
}
