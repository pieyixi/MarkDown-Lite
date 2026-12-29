//! Non-persistent UI: menu, tab drag and reading controls.
use super::*;
use air::{fill, rect};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, RGN_DIFF, SetWindowRgn};
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
#[derive(Default)]
pub(super) struct Desk {
    pub closed: crate::settings::ClosedTabs,
    pub fonts: fonts::Picker,
    pub source: rail::SourceIndex,
    pub match_scroll: usize,
    pub fixed_width: f32,
    pub edit_backdrop: Option<ID2D1Bitmap>,
    pub slider: Option<u8>,
    pub toggles: [bool; 4],
    pub popup: Option<Popup>,
    pub drag: Option<(usize, f32, Option<usize>)>,
    pub style: Option<Typography>,
    pub generation: u64,
    pub focus: bool,
    pub replacing: bool,
    pub replacement: HWND,
    pub replace_ime: HIMC,
    pub pending_match: Option<usize>,
    pub pressed_link: Option<(f32, f32, String)>,
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    New,
    Open,
    Reopen,
    Save,
    SaveAs,
    Undo,
    Redo,
    Find,
    Replace,
    Select,
    Mode,
    Style,
    Focus,
    Reveal,
    Path,
    Settings,
    Quit,
    Close,
    Other,
    Right,
}
use Action::*;
struct Item(Action, &'static str, &'static str, char, bool);
pub(super) struct Popup {
    target: usize,
    items: Vec<Item>,
    x: f32,
    y: f32,
    selected: Option<usize>,
    started: Instant,
}
pub(super) fn logo(_: f32) -> D2D_RECT_F {
    rect(4., 5., rail::W - 8., 44.)
}
impl Popup {
    pub(super) fn moving(&self) -> bool {
        self.started.elapsed() < Duration::from_millis(110)
    }
    fn geometry(&self, width: f32, height: f32) -> (D2D_RECT_F, f32) {
        let step = ((height - 80.) / self.items.len() as f32).clamp(26., 36.);
        let h = step * self.items.len() as f32 + 14.;
        (
            rect(
                self.x.min(width - 292.).max(8.),
                self.y.min(height - h - 8.).max(6.),
                280.,
                h,
            ),
            step,
        )
    }
    pub fn at(&self, x: f32, y: f32, width: f32, height: f32) -> Option<ControlId> {
        let (r, step) = self.geometry(width, height);
        if !point_in_rect(x, y, r) || y < r.top + 7. {
            return None;
        }
        let i = ((y - r.top - 7.) / step) as usize;
        self.items
            .get(i)
            .filter(|item| item.4)
            .map(|_| ControlId::Popup(i))
    }
}
impl AppState {
    pub(super) fn top(&self) -> f32 {
        if self.desk.focus { 0. } else { TOP_BAR }
    }
    pub(super) fn set_focus_mode(&mut self, on: bool) {
        if on
            && (self.documents.is_empty()
                || self.editing
                || self.settings_open
                || self.remote_prompt.is_some()
                || self.preview_image.is_some())
        {
            return;
        }
        self.desk.focus = on;
        self.close_toc_immediately();
        unsafe {
            self.close_search();
            invalidate(self.hwnd)
        }
    }
    // Reserve just the area under the flyout. The native editor and IME stay alive.
    pub(super) fn clip_editor(&self, w: f32, h: f32) {
        if !self.editing || self.edit_control.is_invalid() {
            return;
        }
        unsafe {
            let Some(menu) = &self.desk.popup else {
                SetWindowRgn(self.edit_control, None, true);
                return;
            };
            let (r, _) = menu.geometry(w, h);
            let top = TOP_BAR
                + if self.documents[self.active].external_changed {
                    BANNER_HEIGHT
                } else {
                    0.
                };
            let region = CreateRectRgn(0, 0, w as i32, h as i32);
            let hole = CreateRectRgn(
                (r.left - self.side_width(w)) as i32,
                (r.top - top) as i32,
                (r.right - self.side_width(w)) as i32,
                (r.bottom - top) as i32,
            );
            CombineRgn(Some(region), Some(region), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
            if SetWindowRgn(self.edit_control, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
        }
    }
    pub(super) fn dismiss_menu(&mut self) {
        if self.desk.popup.take().is_some() {
            self.clip_editor(0., 0.);
            unsafe {
                if self.editing {
                    let _ = SetFocus(Some(self.edit_control));
                }
                invalidate(self.hwnd)
            }
        }
    }
    pub(super) fn menu(&mut self, tab: Option<usize>, x: f32, y: f32) {
        if self.settings_open
            || self.desk.focus
            || self.preview_image.is_some()
            || self.remote_prompt.is_some()
        {
            return;
        }
        unsafe {
            self.close_search();
        }
        let target = tab.unwrap_or(self.active);
        let file = self
            .documents
            .get(target)
            .is_some_and(|d| !d.path.as_os_str().is_empty());
        let doc = !self.documents.is_empty();
        let can = |msg| {
            self.editing && unsafe { SendMessageW(self.edit_control, msg, None, None) }.0 != 0
        };
        let path = Item(Path, "复制文件路径", "", '\u{e8c8}', file);
        let show = Item(Reveal, "在文件夹中显示", "", '\u{e838}', file);
        let items = if tab.is_some() {
            vec![
                Item(
                    Close,
                    "关闭标签页",
                    if target == self.active { "Ctrl+W" } else { "" },
                    '\u{e711}',
                    true,
                ),
                Item(
                    Other,
                    "关闭其他标签页",
                    "",
                    '\u{e8bb}',
                    self.documents.len() > 1,
                ),
                Item(
                    Right,
                    "关闭右侧标签页",
                    "",
                    '\u{e76c}',
                    target + 1 < self.documents.len(),
                ),
                show,
                path,
            ]
        } else {
            vec![
                Item(New, "新建文件", "Ctrl+N", '\u{e710}', true),
                Item(Open, "打开文件", "Ctrl+O", '\u{e8e5}', true),
                Item(
                    Reopen,
                    "恢复标签页",
                    "Ctrl+Shift+T",
                    '\u{e777}',
                    self.desk.closed.available(),
                ),
                Item(Save, "保存", "Ctrl+S", '\u{e74e}', doc),
                Item(SaveAs, "另存为", "Ctrl+Shift+S", '\u{e792}', doc),
                Item(Undo, "撤销", "Ctrl+Z", '\u{e7a7}', can(0xc6)),
                Item(Redo, "重做", "Ctrl+Y", '\u{e7a6}', can(0x400 + 85)),
                Item(Find, "查找", "Ctrl+F", '\u{e721}', doc),
                Item(Replace, "查找替换", "Ctrl+H", '\u{e8ab}', doc),
                Item(Select, "全选", "Ctrl+A", '\u{e8b3}', doc),
                Item(
                    Mode,
                    if self.editing {
                        "切换到预览"
                    } else {
                        "切换到编辑"
                    },
                    "Ctrl+E",
                    '\u{e70f}',
                    doc,
                ),
                Item(Style, "阅读排版", "", '\u{e8d2}', true),
                Item(Focus, "专注阅读", "F11", '\u{e740}', doc && !self.editing),
                show,
                path,
                Item(Settings, "设置", "Ctrl+,", '\u{e713}', true),
                Item(Quit, "退出", "Alt+F4", '\u{e7e8}', true),
            ]
        };
        self.desk.popup = Some(Popup {
            target,
            items,
            x,
            y,
            selected: None,
            started: Instant::now(),
        });
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
            let _ = SetFocus(Some(self.hwnd));
            self.ensure_ui_motion_timer();
            invalidate(self.hwnd);
        }
        self.clip_editor(r.right as f32, r.bottom as f32);
    }
    pub(super) fn menu_key(&mut self, key: u32) {
        let Some(p) = self.desk.popup.as_mut() else {
            return;
        };
        match key {
            0x26 | 0x28 => {
                let n = p.items.len();
                let mut pos = p.selected.unwrap_or(if key == 0x26 { 0 } else { n - 1 });
                for _ in 0..n {
                    pos = (pos + if key == 0x26 { n - 1 } else { 1 }) % n;
                    if p.items[pos].4 {
                        break;
                    }
                }
                p.selected = Some(pos);
                unsafe { invalidate(self.hwnd) }
            }
            13 | 32 => {
                if let Some(i) = p.selected {
                    self.run_item(i)
                }
            }
            _ => self.dismiss_menu(),
        }
    }

    pub(super) fn run_item(&mut self, i: usize) {
        let Some(p) = &self.desk.popup else { return };
        let Some(item) = p.items.get(i).filter(|item| item.4) else {
            return;
        };
        let (target, action) = (p.target, item.0);
        self.dismiss_menu();
        let hwnd = self.hwnd;
        let post = |msg| unsafe {
            let _ = PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0));
        };
        match action {
            New => post(WM_NEW_DOCUMENT),
            Open => {
                if let Some(path) = unsafe { open_dialog(hwnd) } {
                    self.open_document(path)
                }
            }
            Reopen => self.reopen_tab(),
            Save => post(WM_SAVE_EDIT),
            SaveAs => post(WM_SAVE_AS),
            Find => post(WM_OPEN_SEARCH),
            Replace => post(WM_REPLACE),
            Mode => post(WM_TOGGLE_EDIT_MODE),
            Quit => post(WM_CLOSE),
            Focus => self.set_focus_mode(true),
            Undo | Redo => unsafe {
                SendMessageW(self.edit_control, editor::STOP_GROUP_TYPING, None, None);
                SendMessageW(
                    self.edit_control,
                    if action == Undo { 0xc7 } else { editor::REDO },
                    None,
                    None,
                );
                post(WM_EDITOR_CHANGED);
            },
            Select => {
                if self.editing {
                    unsafe {
                        SendMessageW(
                            self.edit_control,
                            EDIT_SET_SELECTION,
                            None,
                            Some(LPARAM(-1)),
                        );
                    }
                } else {
                    self.select_all_preview_text()
                }
            }
            Style => self.start_type(),
            Settings => unsafe { self.open_settings() },
            Reveal | Path => {
                if let Some(d) = self.documents.get(target) {
                    if action == Path {
                        if clipboard::set_text(hwnd, &d.path.to_string_lossy()).is_ok() {
                            unsafe { self.show_toast("已复制文件路径") }
                        }
                    } else if let Ok(path) = std::path::absolute(&d.path) {
                        // Select the file, never execute a document or invoke a command shell.
                        let mut windows = [0u16; 512];
                        let n = unsafe { windows_dir(windows.as_mut_ptr(), windows.len() as u32) }
                            as usize;
                        if n > 0 && n < windows.len() {
                            let binary = PathBuf::from(String::from_utf16_lossy(&windows[..n]))
                                .join("explorer.exe");
                            let _ = Command::new(binary)
                                .raw_arg(format!("/select,\"{}\"", path.display()))
                                .spawn();
                        }
                    }
                }
            }
            Close => self.close_document(target),
            Other | Right => {
                if target >= self.documents.len() {
                    return;
                }
                for j in (0..self.documents.len()).rev() {
                    if j == target || action == Right && j < target {
                        continue;
                    }
                    let n = self.documents.len();
                    self.close_document(j);
                    if n == self.documents.len() {
                        break;
                    }
                }
            }
        }
        unsafe { invalidate(hwnd) }
    }
    pub(super) fn draw_menu(&self, t: &ID2D1DCRenderTarget, w: f32, h: f32) -> Result<()> {
        let Some(p) = &self.desk.popup else {
            return Ok(());
        };
        let palette = Palette::for_dark(self.dark);
        let (r, step) = p.geometry(w, h);
        let surface = brush(t, palette.paper)?;
        let muted = brush(t, palette.muted)?;
        let text = brush(t, palette.text)?;
        let off = brush(t, lerp_rgb(palette.paper, palette.text, 0.36))?;
        let line = brush(t, palette.border)?;
        let font = create_format(&self.dwrite, "Segoe MDL2 Assets", 15., false, 22., false)?;
        let alpha = if self.animations_enabled {
            (p.started.elapsed().as_secs_f32() * 10.).min(1.)
        } else {
            1.
        };
        chrome::shadow(t, r, 11., alpha)?;
        fill(t, &line, r, 11.);
        fill(
            t,
            &surface,
            rect(r.left + 1., r.top + 1., 278., r.bottom - r.top - 2.),
            10.,
        );
        for (i, item) in p.items.iter().enumerate() {
            let y = r.top + 7. + step * i as f32;
            if matches!(item.0, Undo | Mode | Reveal) || item.0 == Settings {
                fill(t, &line, rect(r.left + 16., y - 0.5, 248., 1.), 0.);
            }
            let area = rect(r.left + 6., y + 1., 268., step - 2.);
            if item.4 {
                self.feedback(t, area, ControlId::Popup(i), p.selected == Some(i))?;
            }
            let fg = if item.4 { &text } else { &off };
            let aux = if item.4 { &muted } else { &off };
            let baseline = y + step * 0.5 - 11. + (1. - alpha) * 3.;
            draw_text(
                &self.dwrite,
                t,
                &font,
                aux,
                &item.3.to_string(),
                r.left + 18.,
                baseline,
                24.,
            )?;
            draw_text(
                &self.dwrite,
                t,
                &self.formats.outline,
                fg,
                item.1,
                r.left + 48.,
                baseline - 1.,
                142.,
            )?;
            if !item.2.is_empty() {
                let label = text_layout(&self.dwrite, &self.formats.ui, item.2, 106.)?;
                unsafe {
                    label.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                    t.DrawTextLayout(
                        Vector2 {
                            X: r.right - 124.,
                            Y: baseline + 1.,
                        },
                        &label,
                        aux,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
            }
        }
        Ok(())
    }
    pub(super) fn drag_to(&mut self, x: f32, y: f32, width: f32) {
        let Some((i, origin, prev)) = self.desk.drag else {
            return;
        };
        let g = self.tab_geometry(width);
        let slot = if (0. ..TOP_BAR).contains(&y) && (x - origin).abs() > 6. {
            if x < g.tab_left {
                Some(g.start.saturating_sub(1))
            } else if x >= g.tab_right {
                Some((g.start + g.visible).min(self.documents.len().saturating_sub(1)))
            } else {
                g.slot(x).map(|s| g.start + s)
            }
        } else {
            None
        };
        if slot != prev {
            self.desk.drag = Some((i, origin, slot));
            unsafe { invalidate_top_bar(self.hwnd) }
        }
    }
    pub(super) fn reopen_tab(&mut self) {
        if self.settings_open || self.remote_prompt.is_some() || self.preview_image.is_some() {
            return;
        }
        let Some((path, index)) = self.desk.closed.pop() else {
            unsafe { self.show_toast("没有可恢复的标签页") };
            return;
        };
        let old_count = self.documents.len();
        self.open_document(path);
        if self.documents.len() > old_count {
            self.reorder(old_count, index.min(old_count));
        }
        unsafe { invalidate(self.hwnd) };
    }

    pub(super) fn reorder(&mut self, from: usize, to: usize) {
        if from == to || from >= self.documents.len() || to >= self.documents.len() {
            return;
        }
        let doc = self.documents.remove(from);
        self.documents.insert(to, doc);
        self.active = if self.active == from {
            to
        } else if from < self.active && self.active <= to {
            self.active - 1
        } else if to <= self.active && self.active < from {
            self.active + 1
        } else {
            self.active
        };
    }
    pub(super) fn dropped(&mut self, handle: HDROP) {
        let mut paths = Vec::new();
        unsafe {
            for i in 0..DragQueryFileW(handle, u32::MAX, None) {
                let n = DragQueryFileW(handle, i, None);
                let mut buf = vec![0; n as usize + 1];
                if n != 0 && DragQueryFileW(handle, i, Some(&mut buf)) == n {
                    let path = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n as usize]));
                    if path.extension().is_some_and(|e| {
                        matches!(
                            e.to_string_lossy().to_ascii_lowercase().as_str(),
                            "md" | "mdown" | "markdown" | "txt" | "mkd"
                        )
                    }) && path.is_file()
                    {
                        paths.push(path);
                    }
                }
            }
            DragFinish(handle);
        }
        if self.settings_open || self.preview_image.is_some() || self.remote_prompt.is_some() {
            return;
        }
        if paths.is_empty() {
            unsafe { self.show_toast("请拖入 Markdown 或文本文件") }
            return;
        }
        self.dismiss_menu();
        self.set_focus_mode(false);
        if self.editing && unsafe { self.toggle_edit_mode() }.is_err() {
            return;
        }
        for path in paths {
            self.open_document(path);
        }
        unsafe { invalidate(self.hwnd) }
    }
}
use std::os::windows::process::CommandExt;
#[link(name = "kernel32")]
unsafe extern "system" {
    #[link_name = "GetWindowsDirectoryW"]
    fn windows_dir(buffer: *mut u16, size: u32) -> u32;
}
