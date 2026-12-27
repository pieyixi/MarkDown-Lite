//! A local font-family picker. Read DirectWrite names only on first expansion.
use super::*;
use air::{fill, rect};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_bounds_and_pointer_rows() {
        for (w, h) in [(680., 600.), (1100., 820.), (1920., 1080.)] {
            let panel = settings_panel_rect(w, h);
            for slot in 3..=5 {
                let mut f = Picker {
                    slot: Some(slot),
                    families: (0..137).map(|n| (n.to_string(), n.to_string())).collect(),
                    ..Default::default()
                };
                let p = f.bounds(panel);
                assert!(
                    p.left >= panel.left && p.right <= panel.right && p.bottom < panel.bottom - 56.
                );
                f.wheel(-120);
                assert_eq!(
                    f.hit(panel, p.left + 20., p.top + 20.),
                    Some(ControlId::FontRow(3))
                );
                f.press_track(panel, f.thumb(p).top + 5.);
                assert!(f.drag(panel, p.bottom));
                assert_eq!(f.first, f.limit());
                f.move_to(0x23);
                assert_eq!(f.cursor, f.count() - 1);
                f.move_to(0x24);
                assert_eq!((f.cursor, f.first), (0, 0));
                f.close();
                assert!(f.hit(panel, p.left + 20., p.top + 20.).is_none());
                assert!(!f.drag(panel, p.top));
            }
        }
    }
}
use windows::Win32::Graphics::DirectWrite::IDWriteLocalizedStrings;

const ROW: f32 = 33.;
const VISIBLE: usize = 7;
#[derive(Default)]
pub(super) struct Picker {
    families: Vec<(String, String)>,
    slot: Option<u8>,
    first: usize,
    cursor: usize,
    drag: Option<f32>,
    remainder: i32,
    prefix: String,
    last: Option<Instant>,
    opened: Option<Instant>,
}

fn family_name(names: &IDWriteLocalizedStrings, locale: PCWSTR, fallback: bool) -> Option<String> {
    let mut index = 0;
    let mut exists = BOOL::default();
    unsafe {
        names.FindLocaleName(locale, &mut index, &mut exists).ok()?;
        if !exists.as_bool() {
            if !fallback {
                return None;
            }
            index = 0;
        }
        let len = names.GetStringLength(index).ok()? as usize;
        let mut s = vec![0u16; len + 1];
        names.GetString(index, &mut s).ok()?;
        String::from_utf16(&s[..len]).ok()
    }
}
fn collect(factory: &IDWriteFactory) -> Vec<(String, String)> {
    let mut collection = None;
    let mut families = vec![];
    unsafe {
        let _ = factory.GetSystemFontCollection(&mut collection, false);
        if let Some(c) = collection {
            for i in 0..c.GetFontFamilyCount() {
                let Ok(names) = c.GetFontFamily(i).and_then(|f| f.GetFamilyNames()) else {
                    continue;
                };
                let Some(id) = family_name(&names, w!("en-us"), true) else {
                    continue;
                };
                if id.is_empty() || id.starts_with('@') {
                    continue;
                }
                let label = family_name(&names, w!("zh-cn"), false).unwrap_or_else(|| id.clone());
                families.push((id, label));
            }
        }
    }
    if families.is_empty() {
        families.extend([
            ("Microsoft YaHei UI".into(), "微软雅黑 UI".into()),
            ("Consolas".into(), "Consolas".into()),
        ]);
    }
    let pinned = [
        "Microsoft YaHei UI",
        "Microsoft YaHei",
        "DengXian",
        "SimSun",
        "KaiTi",
        "FangSong",
        "SimHei",
        "Noto Sans SC",
        "Cascadia Mono",
        "Consolas",
    ];
    families.sort_by_cached_key(|(id, label)| {
        (
            pinned.iter().position(|s| s == id).unwrap_or(pinned.len()),
            label.is_ascii(),
            id.to_ascii_lowercase(),
        )
    });
    families.dedup_by(|a, b| a.0 == b.0);
    families
}
fn current(style: &Typography, slot: u8) -> &str {
    match slot {
        3 => &style.body,
        4 => &style.heading,
        _ => &style.editor,
    }
}
impl Picker {
    pub fn opacity(&self) -> f32 {
        self.opened.map_or(1., |time| {
            1. - (1. - (time.elapsed().as_secs_f32() / 0.10).min(1.)).powi(2)
        })
    }
    pub fn is_open(&self) -> bool {
        self.slot.is_some()
    }
    pub fn expanded(&self, slot: u8) -> bool {
        self.slot == Some(slot)
    }
    pub fn close(&mut self) {
        self.slot = None;
        self.drag = None;
        self.remainder = 0;
        self.last = None;
        self.opened = None;
        self.prefix.clear();
    }
    pub fn label<'a>(&'a self, name: &'a str) -> &'a str {
        match name {
            "" => "自动",
            "@body" => "跟随正文",
            "Microsoft YaHei UI" => "微软雅黑 UI",
            "Microsoft YaHei" => "微软雅黑",
            "SimSun" => "宋体",
            "KaiTi" => "楷体",
            "DengXian" => "等线",
            "SimHei" => "黑体",
            "FangSong" => "仿宋",
            _ => self
                .families
                .iter()
                .find(|(id, _)| id == name)
                .map_or(name, |(_, s)| s),
        }
    }
    fn count(&self) -> usize {
        self.families.len() + if self.expanded(4) { 2 } else { 0 }
    }
    fn item(&self, i: usize) -> Option<(&str, &str)> {
        let i = if self.expanded(4) {
            match i {
                0 => return Some(("", "自动")),
                1 => return Some(("@body", "跟随正文")),
                _ => i - 2,
            }
        } else {
            i
        };
        self.families
            .get(i)
            .map(|(id, s)| (id.as_str(), s.as_str()))
    }
    pub fn open(&mut self, factory: &IDWriteFactory, slot: u8, s: &Typography) {
        self.close();
        if self.families.is_empty() {
            self.families = collect(factory)
        }
        self.slot = Some(slot);
        self.opened = Some(Instant::now());
        let name = current(s, slot);
        self.cursor = (0..self.count())
            .find(|&i| {
                self.item(i)
                    .is_some_and(|(id, label)| id == name || label == name)
            })
            .unwrap_or(0);
        self.first = self.cursor.saturating_sub(2).min(self.limit());
    }
    fn limit(&self) -> usize {
        self.count().saturating_sub(VISIBLE)
    }
    fn bounds(&self, panel: D2D_RECT_F) -> D2D_RECT_F {
        let q = typography::area(panel, ControlId::Type(self.slot.unwrap_or(3)));
        let w = (q.right - q.left).max(218.);
        let x = if self.expanded(4) {
            q.right - w
        } else {
            q.left
        };
        rect(
            x,
            q.bottom + 5.,
            w,
            ROW * self.count().min(VISIBLE) as f32 + 12.,
        )
    }
    fn thumb(&self, p: D2D_RECT_F) -> D2D_RECT_F {
        let length = p.bottom - p.top - 16.;
        let h = (length * VISIBLE as f32 / self.count().max(1) as f32).clamp(25., length.max(25.));
        rect(
            p.right - 9.,
            p.top + 8. + (length - h) * self.first as f32 / self.limit().max(1) as f32,
            4.,
            h,
        )
    }
    pub fn hit(&self, panel: D2D_RECT_F, x: f32, y: f32) -> Option<ControlId> {
        let q = typography::area(panel, ControlId::Type(self.slot?));
        if point_in_rect(x, y, q) {
            return Some(ControlId::Type(self.slot?));
        }
        let p = self.bounds(panel);
        if !point_in_rect(x, y, p) {
            return None;
        }
        if x >= p.right - 15. && self.limit() > 0 {
            return Some(ControlId::FontTrack);
        }
        let dy = y - p.top - 6.;
        if dy < 0. || dy >= ROW * VISIBLE as f32 {
            return None;
        }
        let i = self.first + (dy / ROW) as usize;
        (i < self.count()).then_some(ControlId::FontRow(i))
    }
    pub fn press_track(&mut self, panel: D2D_RECT_F, y: f32) {
        let q = self.thumb(self.bounds(panel));
        if y < q.top {
            self.scroll(-(VISIBLE as i32))
        } else if y > q.bottom {
            self.scroll(VISIBLE as i32)
        } else {
            self.drag = Some(y - q.top)
        }
    }
    pub fn stop_drag(&mut self) {
        self.drag = None
    }
    pub fn drag(&mut self, panel: D2D_RECT_F, y: f32) -> bool {
        let Some(offset) = self.drag else {
            return false;
        };
        let p = self.bounds(panel);
        let q = self.thumb(p);
        let progress =
            (y - offset - p.top - 8.) / (p.bottom - p.top - 16. - (q.bottom - q.top)).max(1.);
        let first = (progress.clamp(0., 1.) * self.limit() as f32).round() as usize;
        self.scroll(first as i32 - self.first as i32);
        true
    }
    fn scroll(&mut self, rows: i32) {
        self.first = self
            .first
            .saturating_add_signed(rows as isize)
            .min(self.limit());
        self.cursor = self
            .cursor
            .clamp(self.first, (self.first + VISIBLE - 1).min(self.count() - 1));
    }
    pub fn wheel(&mut self, delta: i16) {
        self.remainder -= delta as i32;
        self.scroll(self.remainder / 40);
        self.remainder %= 40;
    }
    fn move_to(&mut self, key: u32) {
        let end = self.count() - 1;
        let i = self.cursor;
        self.cursor = match key {
            0x26 => i.saturating_sub(1),
            0x28 => (i + 1).min(end),
            0x21 => i.saturating_sub(VISIBLE),
            0x22 => (i + VISIBLE).min(end),
            0x24 => 0,
            0x23 => end,
            65..=90 => {
                if self
                    .last
                    .is_none_or(|t| t.elapsed() > Duration::from_millis(850))
                {
                    self.prefix.clear()
                }
                self.last = Some(Instant::now());
                let letter = (key as u8 as char).to_ascii_lowercase();
                self.prefix.push(letter);
                let find = |s: &str| {
                    (1..=end + 1).map(|j| (i + j) % (end + 1)).find(|&n| {
                        self.item(n)
                            .is_some_and(|(id, _)| id.to_ascii_lowercase().starts_with(s))
                    })
                };
                if let Some(n) = find(&self.prefix) {
                    n
                } else {
                    let fallback = letter.to_string();
                    let n = find(&fallback).unwrap_or(i);
                    self.prefix = fallback;
                    n
                }
            }
            _ => return,
        };
        self.first = self
            .first
            .min(self.cursor)
            .max((self.cursor + 1).saturating_sub(VISIBLE));
    }
}
impl AppState {
    pub(super) fn select_font(&mut self, i: usize) {
        let f = &mut self.desk.fonts;
        if let (Some(slot), Some((id, _)), Some(s)) = (f.slot, f.item(i), &mut self.desk.style) {
            let dest = match slot {
                3 => &mut s.body,
                4 => &mut s.heading,
                _ => &mut s.editor,
            };
            *dest = id.into();
        }
        f.close();
        unsafe { self.set_hot_control(None) }
    }
    pub(super) fn font_key(&mut self, key: u32) -> bool {
        let f = &mut self.desk.fonts;
        match key {
            9 => {
                f.close();
                return false;
            }
            27 => f.close(),
            13 | 32 => {
                let i = f.cursor;
                self.select_font(i)
            }
            _ => {
                f.move_to(key);
                unsafe { self.set_hot_control(None) }
            }
        }
        true
    }
    pub(super) fn draw_font_list(
        &self,
        t: &ID2D1DCRenderTarget,
        panel: D2D_RECT_F,
        s: &Typography,
    ) -> Result<()> {
        let f = &self.desk.fonts;
        let Some(slot) = f.slot else { return Ok(()) };
        let p = f.bounds(panel);
        let palette = Palette::for_dark(self.dark);
        let ink = brush(t, palette.text)?;
        let accent = brush(t, palette.accent)?;
        let paper = brush(t, palette.paper)?;
        let edge = brush(t, palette.border)?;
        let muted = brush_with_alpha(t, palette.muted, 0.46)?;
        let tint = brush(t, palette.active_tab)?;
        let font = create_format(&self.dwrite, "Microsoft YaHei UI", 15., false, 22., false)?;
        chrome::shadow(t, p, 9., 1.1)?;
        fill(t, &edge, p, 9.);
        fill(
            t,
            &paper,
            rect(
                p.left + 1.,
                p.top + 1.,
                p.right - p.left - 2.,
                p.bottom - p.top - 2.,
            ),
            8.,
        );
        let hot = matches!(self.interaction.hot, Some(ControlId::FontRow(_)));
        for j in 0..VISIBLE {
            let i = f.first + j;
            let Some((id, label)) = f.item(i) else { break };
            let q = rect(
                p.left + 5.,
                p.top + 6. + ROW * j as f32,
                p.right - p.left - 20.,
                ROW,
            );
            let y = q.top + ROW * 0.5;
            let selected = current(s, slot) == id || current(s, slot) == label;
            if !hot && f.cursor == i {
                fill(t, &tint, q, 5.)
            }
            self.feedback(t, q, ControlId::FontRow(i), false)?;
            draw_single_line_ellipsis(
                &self.dwrite,
                t,
                &font,
                if selected { &accent } else { &ink },
                f.label(id),
                q.left + 9.,
                y - 11.,
                q.right - q.left - 42.,
                22.,
            )?;
            if selected {
                air::line(t, &accent, q.right - 21., y, q.right - 17., y + 4., 1.7);
                air::line(
                    t,
                    &accent,
                    q.right - 17.,
                    y + 4.,
                    q.right - 10.,
                    y - 4.,
                    1.7,
                );
            }
        }
        if f.limit() > 0 {
            fill(t, &muted, f.thumb(p), 2.)
        }
        Ok(())
    }
}
