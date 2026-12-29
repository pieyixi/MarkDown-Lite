//! A position is relative to a laid-out block, not to the window's pixel height.
use super::*;
use crate::settings::Anchor;
#[derive(Default, Clone)]
pub(super) struct Navigation {
    pub pending: Option<Anchor>,
    pub fragment: Option<String>,
    back: Vec<Anchor>,
    forward: Vec<Anchor>,
    editor_at: Option<Anchor>,
    capture_after_layout: bool,
    first_line: usize,
    caret: i32,
}
fn push(stack: &mut Vec<Anchor>, point: Anchor) {
    if stack.last() != Some(&point) {
        if stack.len() == 96 {
            stack.remove(0);
        }
        stack.push(point)
    }
}
impl Document {
    pub(super) fn preview_laid_out(&mut self) {
        if self.nav.capture_after_layout {
            self.nav.editor_at = self.anchor();
            self.nav.capture_after_layout = false;
        }
    }
    pub(super) fn restore_position(&mut self, s: &Settings) {
        if s.remember_positions && !self.path.as_os_str().is_empty() {
            self.scroll = s.position_for(&self.path);
            self.nav.pending = s.anchors.get(self.path.to_string_lossy().as_ref()).copied();
        }
    }
    pub(super) fn anchor(&self) -> Option<Anchor> {
        if let Some(a) = self.nav.pending {
            return Some(a);
        }
        let p = self.positions.borrow();
        if p.ends.is_empty() {
            return self.nav.editor_at;
        }
        let block = p
            .ends
            .partition_point(|&v| v <= self.scroll)
            .min(p.ends.len() - 1);
        let start = block.checked_sub(1).map_or(0., |i| p.ends[i]);
        Some(Anchor {
            block,
            fraction: ((self.scroll - start) / (p.ends[block] - start).max(1.)).clamp(0., 1.),
            at_end: p.last_max > 0.
                && (self.scroll - p.last_max).abs() < 0.5
                && !self.load.pending()
                && p.ends.len() == self.blocks.len(),
        })
    }
    pub(super) fn remember(&self, s: &mut Settings) {
        if self.path.as_os_str().is_empty() || !s.remember_positions {
            return;
        }
        let key = self.path.to_string_lossy().into_owned();
        s.positions.insert(key.clone(), self.scroll.max(0.));
        if let Some(a) = self.anchor() {
            s.anchors.insert(key, a);
        }
    }
    pub(super) fn before_jump(&mut self) {
        self.nav.fragment = None;
        if let Some(point) = self.anchor() {
            push(&mut self.nav.back, point);
            self.nav.forward.clear();
        }
        self.nav.pending = None;
    }
    fn line_at(&self, point: Anchor) -> usize {
        let Some(b) = self.blocks.get(point.block) else {
            return 0;
        };
        let next = self.blocks.get(point.block + 1).map_or_else(
            || self.draft.as_deref().map_or(0, |s| s.lines().count()),
            |b| b.source_line,
        );
        let span = next.saturating_sub(b.source_line).max(1);
        b.source_line
            + (span as f32 * point.fraction)
                .floor()
                .min((span - 1) as f32) as usize
    }
}
pub(super) fn editor_position(hwnd: HWND) -> (usize, i32) {
    let mut sel = editor::Range::default();
    unsafe {
        SendMessageW(
            hwnd,
            0x400 + 52,
            None,
            Some(LPARAM(&mut sel as *mut _ as isize)),
        );
        (
            SendMessageW(hwnd, 0xCE, None, None).0.max(0) as usize,
            sel.start,
        )
    }
}
impl AppState {
    pub(super) fn restore_anchor(&mut self, width: f32) -> Result<()> {
        let Some(d) = self.documents.get(self.active) else {
            return Ok(());
        };
        let Some(a) = d.nav.pending else {
            return Ok(());
        };
        if d.blocks.is_empty() || d.load.pending() && (a.block >= d.blocks.len() || a.at_end) {
            return Ok(());
        }
        let index = a.block.min(d.blocks.len() - 1);
        self.measure_until(self.column(width).1, index + 1, f32::INFINITY)?;
        let p = d.positions.borrow();
        let start = index.checked_sub(1).map_or(0., |i| p.ends[i]);
        let scroll = start + (p.ends[index] - start) * a.fraction.clamp(0., 1.);
        drop(p);
        let d = &mut self.documents[self.active];
        d.scroll = scroll;
        d.pending_end = a.at_end;
        d.nav.pending = None;
        if self.toc_open {
            self.sync_toc_active_to_scroll(width);
        }
        Ok(())
    }
    pub(super) fn navigate(&mut self, forward: bool) {
        if self.editing
            || self.settings_open
            || self.remote_prompt.is_some()
            || self.preview_image.is_some()
        {
            return;
        }
        let Some(d) = self.documents.get_mut(self.active) else {
            return;
        };
        let Some(point) = d.anchor() else { return };
        let (from, to) = if forward {
            (&mut d.nav.forward, &mut d.nav.back)
        } else {
            (&mut d.nav.back, &mut d.nav.forward)
        };
        if let Some(next) = from.pop() {
            push(to, point);
            d.nav.pending = Some(next);
            self.clear_text_selection();
            unsafe { invalidate(self.hwnd) }
        }
    }
    pub(super) fn align_editor(&mut self) {
        let hwnd = self.edit_control;
        let d = &mut self.documents[self.active];
        let point = d.anchor().unwrap_or_default();
        if d.nav
            .editor_at
            .is_none_or(|a| a.block != point.block || (point.fraction - a.fraction).abs() > 0.03)
        {
            let line = d.line_at(point);
            unsafe {
                let index = self.desk.source.position(line);
                editor::select(
                    hwnd,
                    editor::Range {
                        start: index,
                        end: index,
                    },
                );
                let delta = SendMessageW(hwnd, 0xC9, Some(WPARAM(index as usize)), None).0
                    - editor_position(hwnd).0 as isize;
                SendMessageW(hwnd, 0xB6, None, Some(LPARAM(delta)));
            }
        }
        d.nav.editor_at = Some(point);
        (d.nav.first_line, d.nav.caret) = editor_position(hwnd);
    }
    pub(super) fn capture_editor_anchor(&mut self) {
        let d = &mut self.documents[self.active];
        let (first, caret) = editor_position(self.edit_control);
        d.nav.capture_after_layout = true;
        if first == d.nav.first_line && caret == d.nav.caret && d.nav.editor_at.is_some() {
            d.nav.pending = d.nav.editor_at;
            return;
        }
        let pos = if caret != d.nav.caret {
            caret
        } else {
            unsafe { SendMessageW(self.edit_control, 0xBB, Some(WPARAM(first)), None).0 as i32 }
        };
        let line = self.desk.source.line_at(pos);
        let block = d
            .blocks
            .partition_point(|b| b.source_line <= line)
            .saturating_sub(1);
        if let Some(b) = d.blocks.get(block) {
            let next = d.blocks.get(block + 1).map_or_else(
                || d.draft.as_deref().map_or(0, |s| s.lines().count()),
                |b| b.source_line,
            );
            let point = Anchor {
                block,
                fraction: (line.saturating_sub(b.source_line) as f32
                    / next.saturating_sub(b.source_line).max(1) as f32)
                    .min(1.),
                at_end: false,
            };
            d.nav.pending = Some(point);
            d.nav.editor_at = Some(point);
        }
    }
}

impl Document {
    pub(super) fn seek_fragment(&mut self, fragment: String) -> bool {
        if self.load.pending() {
            self.nav.fragment = Some(fragment);
            return true;
        }
        let Some(block) = crate::links::heading(&self.blocks, &fragment) else {
            return false;
        };
        self.before_jump();
        self.pending_end = false;
        self.nav.pending = Some(Anchor {
            block,
            fraction: 0.,
            at_end: false,
        });
        true
    }
}

impl AppState {
    pub(super) fn link_at(&self, x: f32, y: f32) -> Option<&str> {
        if self.editing
            || self.settings_open
            || self.remote_prompt.is_some()
            || self.preview_image.is_some()
            || y < self.top()
        {
            return None;
        }
        let doc = self.documents.get(self.active)?;
        let region = self
            .text_regions
            .iter()
            .find(|r| r.link_origin.is_some() && point_in_rect(x, y, r.rect))?;
        let (index, offset) = region.link_origin?;
        let mut trailing = BOOL::default();
        let mut inside = BOOL::default();
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            region
                .layout
                .HitTestPoint(
                    x - region.origin_x,
                    y - region.origin_y,
                    &mut trailing,
                    &mut inside,
                    &mut hit,
                )
                .ok()?;
        }
        if !inside.as_bool() || hit.textPosition >= region.length_utf16 {
            return None;
        }
        let pos = offset + hit.textPosition;
        doc.blocks
            .get(index)?
            .links
            .iter()
            .find(|link| pos >= link.start_utf16 && pos - link.start_utf16 < link.length_utf16)
            .map(|link| link.target.as_str())
    }

    pub(super) fn follow_link(&mut self, target: &str) {
        use crate::links::{self, Destination};
        let Some(doc) = self.documents.get(self.active) else {
            return;
        };
        match links::resolve(&doc.path, target) {
            Some(Destination::Document { path, fragment }) => {
                if let Some(path) = path {
                    self.open_document(path.clone());
                    if !self
                        .documents
                        .get(self.active)
                        .is_some_and(|d| same_file(&d.path, &path))
                    {
                        return;
                    }
                }
                self.clear_text_selection();
                if let Some(fragment) = fragment
                    && !self.documents[self.active].seek_fragment(fragment)
                {
                    unsafe { self.show_toast("未找到链接指向的标题") };
                }
            }
            Some(Destination::Web) => {
                let prompt = wide(&format!("复制网页链接到剪贴板？\n\n{target}"));
                unsafe {
                    if MessageBoxW(
                        Some(self.hwnd),
                        PCWSTR(prompt.as_ptr()),
                        APP_TITLE,
                        MB_YESNO | MB_ICONQUESTION,
                    ) == IDYES
                    {
                        self.show_toast(if clipboard::set_text(self.hwnd, target).is_ok() {
                            "已复制链接"
                        } else {
                            "复制链接失败"
                        });
                    }
                }
            }
            None => unsafe {
                self.show_toast("无法打开此链接，仅支持文内标题和相对 Markdown 路径")
            },
        }
    }
}
