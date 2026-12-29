use super::*;
use air::{fill, rect};

pub(super) fn toggle(r: D2D_RECT_F) -> D2D_RECT_F {
    rect(r.right - 114., r.bottom + 4., 46., 32.)
}
pub(super) fn row(r: D2D_RECT_F) -> D2D_RECT_F {
    rect(r.left, r.bottom + 40., r.right - r.left, 40.)
}
pub(super) fn action(r: D2D_RECT_F, all: bool) -> D2D_RECT_F {
    let w = (r.right - r.left - 6.) / 2.;
    rect(
        if all { r.right - w } else { r.left },
        row(r).bottom + 6.,
        w,
        32.,
    )
}
impl AppState {
    pub(super) fn open_replace(&mut self) -> std::result::Result<(), String> {
        if self.documents.is_empty() {
            return Ok(());
        }
        if !self.editing {
            unsafe {
                self.toggle_edit_mode()?;
            }
        }
        unsafe {
            self.open_search();
        }
        if !self.search.open {
            return Ok(());
        }
        unsafe {
            if self.desk.replacement.is_invalid() {
                let control = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    w!(""),
                    WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                    0,
                    0,
                    100,
                    24,
                    Some(self.hwnd),
                    None,
                    None,
                    None,
                )
                .map_err(|e| e.to_string())?;
                self.desk.replacement = control;
                self.desk.replace_ime = ImmCreateContext();
                if !self.desk.replace_ime.is_invalid() {
                    let _ = ImmAssociateContext(control, self.desk.replace_ime);
                }
                SendMessageW(
                    control,
                    WM_SETFONT,
                    Some(WPARAM(self.search_font.0 as usize)),
                    Some(LPARAM(1)),
                );
                SendMessageW(
                    control,
                    EDIT_SET_CUE_BANNER,
                    Some(WPARAM(1)),
                    Some(LPARAM(w!("替换为…").as_ptr() as isize)),
                );
            }
            self.desk.replacing = true;
            let mut r = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut r);
            self.resize_edit_control(r.right, r.bottom);
            self.position_search_control(r.right);
            let _ = ShowWindow(self.desk.replacement, SW_SHOW);
            invalidate(self.hwnd);
        }
        Ok(())
    }
    pub(super) fn hide_replace(&mut self) {
        self.desk.pending_match = None;
        if self.desk.replacing {
            self.desk.replacing = false;
            unsafe {
                let _ = ShowWindow(self.desk.replacement, SW_HIDE);
            }
        }
    }
    pub(super) fn replace_match(&mut self, all: bool) {
        if !self.editing || !self.desk.replacing || self.search.query.is_empty() {
            return;
        }
        // An edit notification is queued, so a second immediate action could
        // otherwise apply the old coordinates to already replaced text.
        if self.editor_refresh_pending || self.desk.pending_match.is_some() {
            return;
        }
        let i = self.search.current;
        let hwnd = self.edit_control;
        let count = self.search.editor_matches.len();
        if count == 0 || i >= count {
            return;
        }
        let mut buf =
            vec![0; unsafe { GetWindowTextLengthW(self.desk.replacement) }.max(0) as usize + 1];
        let len = unsafe { GetWindowTextW(self.desk.replacement, &mut buf) }.max(0) as usize;
        let ranges = if all {
            &self.search.editor_matches[..]
        } else {
            &self.search.editor_matches[i..=i]
        };
        let start = ranges[0].start;
        let end = ranges.last().unwrap().end;
        // Build a single replacement spanning the matches. One native undo restores
        // the original text, including every CR and supplementary character.
        let mut out = Vec::new();
        if all {
            let src = match unsafe { editor::units(hwnd) } {
                Ok(units) => units,
                Err(error) => {
                    unsafe { self.show_toast(error) };
                    return;
                }
            };
            let mut prev = start as usize;
            let size = (end - start) as usize + count.saturating_mul(len);
            if size > 64 * 1024 * 1024 || end as usize > src.len() {
                unsafe { self.show_toast("替换内容过长，请缩小范围") };
                return;
            }
            for r in ranges {
                out.extend_from_slice(&src[prev..r.start as usize]);
                out.extend_from_slice(&buf[..len]);
                prev = r.end as usize;
            }
        } else {
            out.extend_from_slice(&buf[..len]);
        }
        self.desk.pending_match = Some(start as usize + out.len());
        out.push(0);
        unsafe {
            SendMessageW(hwnd, editor::STOP_GROUP_TYPING, None, None);
            editor::select(hwnd, editor::Range { start, end });
            SendMessageW(
                hwnd,
                0xc2,
                Some(WPARAM(1)),
                Some(LPARAM(out.as_ptr() as isize)),
            );
            SendMessageW(hwnd, editor::STOP_GROUP_TYPING, None, None);
            let _ = SetFocus(Some(self.desk.replacement));
            if !self.editor_refresh_pending {
                self.editor_refresh_pending = true;
                let _ = PostMessageW(Some(self.hwnd), WM_EDITOR_CHANGED, WPARAM(0), LPARAM(0));
            }
            if all {
                self.show_toast(format!("已替换 {count} 处"));
            }
            invalidate(self.hwnd)
        }
    }

    pub(super) fn draw_replace(&self, t: &ID2D1DCRenderTarget, r: D2D_RECT_F) -> Result<()> {
        let p = Palette::for_dark(self.dark);
        let muted = brush(t, p.muted)?;
        let accent = brush(t, p.accent)?;
        let bg = brush(t, if self.dark { 0x20262D } else { 0xF7F9FC })?;
        let b = toggle(r);
        fill(t, &bg, b, 8.);
        self.feedback(t, b, ControlId::ToggleReplace, self.desk.replacing)?;
        draw_text_centered(
            &self.dwrite,
            t,
            &self.formats.outline,
            &accent,
            if self.desk.replacing {
                "收起"
            } else {
                "替换"
            },
            b,
        )?;
        if self.desk.replacing {
            let box_r = row(r);
            let edge = brush(t, p.border)?;
            fill(t, &bg, box_r, 8.);
            {
                unsafe {
                    t.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: box_r,
                            radiusX: 8.,
                            radiusY: 8.,
                        },
                        if GetFocus() == self.desk.replacement {
                            &accent
                        } else {
                            &edge
                        },
                        1.25,
                        None,
                    )
                }
            }
            for all in [false, true] {
                let b = action(r, all);
                self.feedback(t, b, ControlId::Replace(all), false)?;
                draw_text_centered(
                    &self.dwrite,
                    t,
                    &self.formats.outline,
                    if self.search.editor_matches.is_empty() {
                        &muted
                    } else {
                        &accent
                    },
                    if all { "全部替换" } else { "替换" },
                    b,
                )?;
            }
        }
        Ok(())
    }
}
