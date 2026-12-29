use crate::cache::{self, Cache};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::mem::{size_of, size_of_val, zeroed};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::{COLORREF, GENERIC_READ, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_HIT_TEST_METRICS, DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteFontCollection, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush,
    DEFAULT_CHARSET, DeleteObject, EndPaint, FF_DONTCARE, FF_MODERN, FIXED_PITCH, FW_NORMAL,
    GetMonitorInfoW, HBRUSH, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromRect, MonitorFromWindow, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, SetBkColor, SetTextColor, UpdateWindow,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    IWICPalette, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegSetValueExW,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::Ime::{
    HIMC, ImmAssociateContext, ImmCreateContext, ImmDestroyContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VK_CONTROL, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::Shell::{
    SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SetCurrentProcessExplicitAppUserModelID,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, PCWSTR, PWSTR, Result, w};
use windows_numerics::Vector2;

use crate::clipboard;
use crate::markdown::{self, Block, BlockKind, CellAlignment, InlineStyleKind};
use crate::progressive::Load;
use crate::{editor, file_text, progressive, search};
mod air;
mod chrome;
mod rail;
use crate::math_vector::{GeometryCache, VectorFormula};
use crate::settings::Settings;
use air::{Outline, TOC_FOOT, TOC_ROW};
mod navigation;
mod reading;
#[cfg(test)]
mod smoke;
use crate::settings::Typography;

const CLASS_NAME: PCWSTR = w!("MarkDown.Native.Window");
const APP_TITLE: PCWSTR = w!("MarkDown");
const TOP_BAR: f32 = 55.;
const TAB_WIDTH: f32 = 232.;
const WINDOW_BUTTON: f32 = 42.;

const DIALOG_TIMER: usize = 6;
const FILE_WATCH_TIMER: usize = 1;
const FILE_WATCH_INTERVAL_MS: u32 = 750;
const BACKGROUND_LOAD_TIMER: usize = 2;
const BACKGROUND_LOAD_INTERVAL_MS: u32 = 50;
const COPY_FEEDBACK_TIMER: usize = 3;
const COPY_FEEDBACK_INTERVAL_MS: u32 = 1500;
const UI_MOTION_TIMER: usize = 4;
const UI_MOTION_INTERVAL_MS: u32 = 16;
const BANNER_HEIGHT: f32 = 42.0;
const PROGRESSIVE_FILE_THRESHOLD: u64 = 2 * 1024 * 1024;
const INITIAL_READ_BYTES: u64 = 512 * 1024;
const WM_TOGGLE_MAXIMIZE: u32 = WM_APP + 1;
const COPYDATA_OPEN_DOCUMENT: usize = 0x4D44_4F50;
const WM_TOGGLE_EDIT_MODE: u32 = WM_APP + 2;
const WM_SAVE_EDIT: u32 = WM_APP + 3;
const WM_TOGGLE_THEME: u32 = WM_APP + 4;
const WM_OPEN_SEARCH: u32 = WM_APP + 5;
const WM_CLOSE_SEARCH: u32 = WM_APP + 6;
const WM_SEARCH_NEXT: u32 = WM_APP + 7;
const WM_SEARCH_PREVIOUS: u32 = WM_APP + 8;
const WM_NEW_DOCUMENT: u32 = WM_APP + 9;
const WM_SAVE_AS: u32 = WM_APP + 10;
const WM_REPLACE: u32 = WM_APP + 12;
const WM_EDITOR_CHANGED: u32 = WM_APP + 11;
const EDIT_SET_MODIFY: u32 = 0x00B9;
const EDIT_SET_MARGINS: u32 = 0x00D3;
const EDIT_SET_CUE_BANNER: u32 = 0x1501;
const EDIT_SET_SELECTION: u32 = 0x00B1;

#[derive(Clone)]
struct TocEntry {
    block_index: usize,
    level: u8,
    title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowGeometry {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

fn fit_window_to_work_area(saved: Option<WindowGeometry>, work_area: RECT) -> WindowGeometry {
    let available_width = (work_area.right - work_area.left).max(1);
    let available_height = (work_area.bottom - work_area.top).max(1);
    let width = saved
        .map_or(1120, |geometry| geometry.width)
        .clamp(640.min(available_width), available_width);
    let height = saved
        .map_or(780, |geometry| geometry.height)
        .clamp(480.min(available_height), available_height);
    let default_x = work_area.left + (available_width - width) / 2;
    let default_y = work_area.top + (available_height - height) / 2;
    WindowGeometry {
        x: saved
            .map_or(default_x, |geometry| geometry.x)
            .clamp(work_area.left, work_area.right - width),
        y: saved
            .map_or(default_y, |geometry| geometry.y)
            .clamp(work_area.top, work_area.bottom - height),
        width,
        height,
    }
}

#[cfg(test)]
mod interaction_tests {
    use super::*;

    #[test]
    fn edit_status_tracks_saved_content_not_last_keystroke() {
        let mut document = Document::untitled(1);
        document.update_edit_status("甲");
        assert_eq!(document.save_status, SaveStatus::Dirty);
        document.update_edit_status("");
        assert_eq!(document.save_status, SaveStatus::Clean);
        document.saved_source = Some("甲".into());
        document.ever_saved = true;
        document.update_edit_status("甲乙");
        assert_eq!(document.save_status, SaveStatus::Dirty);
        document.update_edit_status("甲");
        assert_eq!(document.save_status, SaveStatus::Saved);
    }

    #[test]
    fn editable_reload_uses_one_valid_snapshot_for_both_views() {
        let path = std::env::temp_dir().join(format!("markdown-reload-{}.md", std::process::id()));
        let raw = "\u{feff}# 标题\r\n\r\n新内容".as_bytes();
        fs::write(&path, raw).unwrap();
        let doc = Document::read(&path, true).unwrap();
        assert_eq!(doc.draft.as_deref(), Some("# 标题\n\n新内容"));
        assert_eq!(doc.saved_source, doc.draft);
        assert_eq!(doc.disk_baseline.as_deref(), Some(raw));
        assert!(doc.plain_text.contains("新内容"));
        for invalid in [b"a\0b".as_slice(), b"\xff"] {
            fs::write(&path, invalid).unwrap();
            assert!(Document::read(&path, true).is_err());
            assert!(Document::open(&path).is_ok());
        }
        fs::remove_file(&path).unwrap();
        assert!(Document::read(&path, true).is_err());
    }

    #[test]
    fn saving_a_draft_does_not_mark_its_preview_current() {
        let mut doc = Document::untitled(1);
        assert!(doc.update_draft("# 一".into()));
        doc.saved_source = doc.draft.clone();
        doc.ever_saved = true;
        doc.save_status = SaveStatus::Saved;
        assert!(!doc.update_draft("# 一".into()));
        assert!(doc.preview_stale);
        doc.refresh_preview(1.);
        assert_eq!(doc.blocks[0].text, "一");
        assert_eq!(doc.toc.all.len(), 1);
        doc.code_scroll.insert(0, 10.);
        doc.refresh_preview(1.);
        assert_eq!(doc.code_scroll.get(&0), Some(&10.));
        assert!(doc.update_draft("".into()));
        doc.refresh_preview(1.);
        assert!(doc.blocks.is_empty() && doc.toc.is_empty() && doc.plain_text.is_empty());
        assert!(doc.code_scroll.is_empty());
    }

    #[test]
    fn long_toc_wheel_scrolls_and_clamps() {
        assert_eq!(toc_scroll_after_wheel(0, 40, -120.0), 3);
        assert_eq!(toc_scroll_after_wheel(39, 40, -120.0), 40);
        assert_eq!(toc_scroll_after_wheel(2, 40, 120.0), 0);
    }

    #[test]
    fn toc_click_includes_scrolled_offset_and_rejects_empty_rows() {
        assert_eq!(toc_row_index(12, 31, 8, 20, 51), Some(20));
        assert_eq!(toc_row_index(31, 31, 19, 20, 51), Some(50));
        assert_eq!(toc_row_index(0, 0, 10, 20, 4), None);
    }

    #[test]
    fn overflowing_tabs_keep_the_active_document_visible() {
        let first = calculate_tab_geometry(20, 0, 1120.0);
        assert!(first.overflow);
        assert_eq!(first.start, 0);
        let last = calculate_tab_geometry(20, 19, 1120.0);
        assert!(last.start <= 19 && 19 < last.start + last.visible);
        assert!(last.tab_right > last.tab_left);
    }

    #[test]
    fn preview_clipboard_text_contains_rendered_content_not_markdown_syntax() {
        let blocks = markdown::parse(
            "# 标题\n\n正文 **粗体** 与 `inline code`。\n\n- 项目\n\n| 左 | 右 |\n| --- | --- |\n| A | B |",
        );
        let (plain, offsets) = build_plain_document(&blocks);
        assert!(plain.contains("标题\r\n正文 粗体 与 inline code。"));
        assert!(plain.contains("•  项目"));
        assert!(plain.contains("左\t右"));
        assert!(!plain.contains(['#', '*', '`', '|']));
        assert_eq!(offsets.len(), blocks.len());
    }

    #[test]
    fn utf16_selection_preserves_spaces_and_chinese_text() {
        let value = "甲  乙\r\n丙";
        assert_eq!(utf16_slice(value, 1, 8), "  乙\r\n丙");
    }

    #[test]
    fn first_window_is_centered_and_saved_window_is_kept_on_screen() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(
            fit_window_to_work_area(None, work),
            WindowGeometry {
                x: 400,
                y: 130,
                width: 1120,
                height: 780
            }
        );
        let restored = fit_window_to_work_area(
            Some(WindowGeometry {
                x: 1900,
                y: 1000,
                width: 900,
                height: 700,
            }),
            work,
        );
        assert_eq!((restored.x, restored.y), (1020, 340));
    }

    #[test]
    fn ui_motion_reaches_exact_endpoints() {
        let started = Instant::now();
        let motion = ScalarMotion {
            from: 0.25,
            to: 1.0,
            started,
            duration: Duration::from_millis(140),
            ease: MotionEase::OutCubic,
        };
        assert!((motion.value(started) - 0.25).abs() < f32::EPSILON);
        assert!((motion.value(started + Duration::from_millis(140)) - 1.0).abs() < f32::EPSILON);
        assert!(motion.finished(started + Duration::from_millis(141)));
    }

    #[test]
    fn reduced_motion_finishes_immediately() {
        let started = Instant::now();
        let motion = ScalarMotion {
            from: 0.0,
            to: 1.0,
            started,
            duration: Duration::ZERO,
            ease: MotionEase::Linear,
        };
        assert_eq!(motion.value(started), 1.0);
        assert!(motion.finished(started));
    }

    #[test]
    fn settings_about_content_has_room_above_footer() {
        for height in [600.0, 780.0, 1080.0] {
            let rect = settings_panel_rect(1120.0, height);
            let last_shortcut_bottom = rect.top + 130.0 + (rect.bottom - rect.top - 176.0) - 4.;
            let footer_top = rect.bottom - 30.0;
            assert!(last_shortcut_bottom + 20.0 <= footer_top);
        }
    }

    #[test]
    fn search_tools_stay_inside_side_pane() {
        for width in [680.0, 1120.0, 1920.0] {
            let rect = search_panel_rect(width, TOP_BAR);
            assert_eq!(rect.left, rail::W + 12.);
            assert_eq!(rect.right, rail::W + air::sidebar_width(width) - 12.);
            assert!(replace::toggle(rect).right <= chrome::step_rect(rect, false).left);
            assert!(replace::action(rect, true).bottom < TOP_BAR + 226.);
            assert!(replace::action(rect, false).right < replace::action(rect, true).left);
        }
    }

    #[test]
    fn long_text_reflows_inside_reading_column() -> Result<()> {
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let cases = [
            "用于检查自动换行的长标题".repeat(60),
            "ABC1234567890".repeat(100),
            "连续中文、英语 Markdown 与标点。".repeat(120),
        ];
        for zoom in [0.7, 1.0, 2.0] {
            let fonts = Formats::new(&factory, zoom, false, &Typography::default())?;
            for available in [376., 680., 1100., 1920.] {
                let width = reading::column_width(available, zoom);
                assert!(width <= available - 40.);
                for (format, value) in [
                    (&fonts.h1, &cases[0]),
                    (&fonts.h2, &cases[1]),
                    (&fonts.body, &cases[2]),
                ] {
                    let layout = text_layout(&factory, format, value, width)?;
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    unsafe {
                        layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                        layout.GetMetrics(&mut metrics)?;
                    }
                    assert!(metrics.lineCount > 1);
                    assert!(
                        metrics.width <= width + 1.,
                        "{} > {width} at {zoom}",
                        metrics.width
                    );
                    let end = value.encode_utf16().count() as u32 - 1;
                    let last = text_range_rects(&layout, end, 1, 0., 0.);
                    assert!(last.iter().any(|r| r.top > 0.
                        && r.bottom <= metrics.height + 1.
                        && r.right <= width + 1.));
                }
            }
        }
        Ok(())
    }
    #[test]
    fn table_width_budget_and_outline_boundaries() {
        let rows = markdown::parse("|短|内容|末|\n|--|--|--|\n|一|长文本换行长文本换行| |");
        let widths = reading::table_widths(&rows, 332., 2.);
        assert!(widths[1] > widths[0]);
        assert!((widths.iter().sum::<f32>() - 332.).abs() < 0.01);
        assert_eq!(block_display_text(&rows[1]), "一\t长文本换行长文本换行\t");
        for width in [680., 1100., 1920.] {
            let tabs = calculate_tab_geometry(90, 89, width);
            assert!(tabs.tab_right < air::tools_start(width));
            assert!(tabs.tab_left >= rail::W);
        }
    }

    #[test]
    fn empty_open_button_is_centered_and_clear_of_titlebar() {
        let rect = empty_open_button_rect(1120.0, 780.0);
        assert_eq!(rect.left - rail::W, 1120.0 - rect.right);
        assert!(rect.top > TOP_BAR);
        assert_eq!(rect.right - rect.left, 132.0);
        assert_eq!(rect.bottom - rect.top, 42.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SaveStatus {
    Clean,
    Dirty,
    Saved,
}

#[derive(Clone)]
struct Document {
    nav: navigation::Navigation,
    path: PathBuf,
    title: String,
    blocks: Vec<Block>,
    positions: RefCell<reading::Positions>,
    toc: Outline,
    scroll: f32,
    modified: Option<SystemTime>,
    external_changed: bool,
    load: Load,
    pending_end: bool,
    code_scroll: HashMap<usize, f32>,
    content_height: f32,
    preview_stale: bool,
    draft: Option<String>,
    saved_source: Option<String>,
    disk_baseline: Option<Vec<u8>>,
    ever_saved: bool,
    editor: HWND,
    editor_ime: HIMC,
    save_status: SaveStatus,
    plain_text: String,
    plain_offsets: Vec<u32>,
}

impl Document {
    fn update_edit_status(&mut self, source: &str) {
        self.save_status = if self.saved_source.as_deref() != Some(source) {
            SaveStatus::Dirty
        } else if self.ever_saved {
            SaveStatus::Saved
        } else {
            SaveStatus::Clean
        };
    }
    fn update_draft(&mut self, source: String) -> bool {
        if self.draft.as_deref() == Some(&source) {
            return false;
        }
        self.update_edit_status(&source);
        self.draft = Some(source);
        self.preview_stale = true;
        true
    }

    fn install_preview(&mut self, preview: PreparedPreview, zoom: f32) {
        self.load = Load::Complete;
        self.preview_stale = false;
        self.code_scroll.clear();
        self.positions = Default::default();
        self.toc = preview.toc;
        self.plain_text = preview.plain_text;
        self.plain_offsets = preview.plain_offsets;
        self.content_height = preview.content_height * zoom;
        self.blocks = preview.blocks;
    }

    fn refresh_preview(&mut self, zoom: f32) {
        if self.preview_stale
            && let Some(source) = &self.draft
        {
            self.install_preview(PreparedPreview::parse(source), zoom);
        }
    }

    fn untitled(number: usize) -> Self {
        Self {
            nav: Default::default(),
            path: PathBuf::new(),
            title: format!("未命名 {number}"),
            blocks: Vec::new(),
            positions: Default::default(),
            toc: Outline::default(),
            scroll: 0.0,
            modified: None,
            external_changed: false,
            load: Load::Complete,
            pending_end: false,
            code_scroll: HashMap::new(),
            content_height: 0.0,
            preview_stale: false,
            draft: Some(String::new()),
            saved_source: Some(String::new()),
            disk_baseline: None,
            ever_saved: false,
            editor: HWND::default(),
            editor_ime: HIMC::default(),
            save_status: SaveStatus::Clean,
            plain_text: String::new(),
            plain_offsets: Vec::new(),
        }
    }
    fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        Self::read(path.as_ref(), false)
    }

    fn read(path: &Path, editable: bool) -> std::io::Result<Self> {
        let path = std::path::absolute(path)?;
        let file = fs::File::open(&path)?;
        let metadata = file.metadata()?;
        let loading = !editable && metadata.len() > PROGRESSIVE_FILE_THRESHOLD;
        let mut bytes = Vec::with_capacity(metadata.len().min(INITIAL_READ_BYTES) as usize);
        file.take(if loading {
            INITIAL_READ_BYTES
        } else {
            u64::MAX
        })
        .read_to_end(&mut bytes)?;
        let draft = editable
            .then(|| file_text::decode(&bytes))
            .transpose()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let source = draft
            .as_deref()
            .map(std::borrow::Cow::Borrowed)
            .unwrap_or_else(|| file_text::preview(&bytes, loading));
        let PreparedPreview {
            blocks,
            toc,
            content_height,
            plain_text,
            plain_offsets,
        } = PreparedPreview::parse(&source);
        let title = path
            .file_name()
            .unwrap_or_else(|| OsStr::new("README.md"))
            .to_string_lossy()
            .into_owned();
        let modified = metadata.modified().ok();
        Ok(Self {
            nav: Default::default(),
            path,
            title,
            blocks,
            positions: Default::default(),
            toc,
            scroll: 0.0,
            modified,
            external_changed: false,
            load: if loading {
                Load::Waiting
            } else {
                Load::Complete
            },
            pending_end: false,
            code_scroll: HashMap::new(),
            content_height,
            preview_stale: false,
            saved_source: draft.clone(),
            draft,
            disk_baseline: editable.then_some(bytes),
            ever_saved: false,
            editor: HWND::default(),
            editor_ime: HIMC::default(),
            save_status: SaveStatus::Clean,
            plain_text,
            plain_offsets,
        })
    }
}

fn block_display_text(block: &Block) -> String {
    match block.kind {
        BlockKind::Bullet => block.list_marker.as_ref().map_or_else(
            || block.text.clone(),
            |mark| format!("{mark}  {}", block.text),
        ),
        BlockKind::TableRow(_) => block
            .text
            .strip_suffix('\u{1f}')
            .unwrap_or(&block.text)
            .split('\u{1f}')
            .collect::<Vec<_>>()
            .join("\t"),
        BlockKind::Rule => String::new(),
        _ => block.text.clone(),
    }
}

fn build_plain_document(blocks: &[Block]) -> (String, Vec<u32>) {
    let mut text = String::new();
    let mut offsets = Vec::with_capacity(blocks.len());
    let mut utf16_offset = 0_u32;
    for (index, block) in blocks.iter().enumerate() {
        offsets.push(utf16_offset);
        let display = block_display_text(block);
        utf16_offset = utf16_offset.saturating_add(display.encode_utf16().count() as u32);
        text.push_str(&display);
        if index + 1 < blocks.len() {
            text.push_str("\r\n");
            utf16_offset = utf16_offset.saturating_add(2);
        }
    }
    (text, offsets)
}

fn utf16_slice(value: &str, start: u32, end: u32) -> String {
    let units: Vec<_> = value
        .encode_utf16()
        .skip(start as usize)
        .take(end.saturating_sub(start) as usize)
        .collect();
    String::from_utf16_lossy(&units)
}

fn toc_from_blocks(blocks: &[Block]) -> Outline {
    Outline::new(
        blocks
            .iter()
            .enumerate()
            .filter_map(|(block_index, block)| match block.kind {
                BlockKind::Heading(level) => Some(TocEntry {
                    block_index,
                    level,
                    title: block.text.replace(['\n', '\r'], " "),
                }),
                _ => None,
            })
            .collect(),
    )
}

fn estimate_document_height(blocks: &[Block]) -> f32 {
    let mut height = 150.0;
    for block in blocks {
        height += match &block.kind {
            BlockKind::Heading(1) => 70.0,
            BlockKind::Heading(2) => 58.0,
            BlockKind::Heading(_) => 48.0,
            BlockKind::Code(_) => 70.0 + block.text.lines().count().max(1) as f32 * 22.0,
            BlockKind::Image(_) => 348.0,
            BlockKind::TableRow(_) => {
                let longest = block
                    .text
                    .split('\u{1f}')
                    .map(|cell| cell.chars().count())
                    .max()
                    .unwrap_or(1);
                18.0 + (longest.max(1) as f32 / 20.0).ceil() * 26.0
            }
            BlockKind::Math => 96.0,
            BlockKind::Rule => 24.0,
            _ => {
                let lines = (block.text.chars().count().max(1) as f32 / 24.0).ceil();
                16.0 + lines * 30.0
            }
        };
    }
    height
}

// Only portable data crosses the thread boundary. DirectWrite layout and
// native controls remain on the UI thread.
struct PreparedPreview {
    blocks: Vec<Block>,
    toc: Outline,
    content_height: f32,
    plain_text: String,
    plain_offsets: Vec<u32>,
}
impl PreparedPreview {
    fn parse(source: &str) -> Self {
        let blocks = markdown::parse(source);
        let (plain_text, plain_offsets) = build_plain_document(&blocks);
        Self {
            toc: toc_from_blocks(&blocks),
            content_height: estimate_document_height(&blocks),
            blocks,
            plain_text,
            plain_offsets,
        }
    }
}

struct LoadedDocument {
    id: u64,
    preview: Option<PreparedPreview>,
}

struct RemoteDownload {
    url: String,
    path: Option<PathBuf>,
}

#[derive(Clone)]
struct ImageAsset {
    bitmap: ID2D1Bitmap,
    width: f32,
    height: f32,
}

#[derive(Default)]
struct SearchState {
    source: Vec<u16>,
    open: bool,
    query: String,
    matches: Vec<search::Hit>,
    editor_matches: Vec<editor::Range>,
    current: usize,
}

impl SearchState {
    fn len(&self) -> usize {
        self.matches.len() + self.editor_matches.len()
    }
}

#[derive(Clone, Copy)]
struct Palette {
    background: u32,
    paper: u32,
    top: u32,
    text: u32,
    muted: u32,
    border: u32,
    accent: u32,
    code: u32,
    active_tab: u32,
    search_hit: u32,
    banner: u32,
    frame: u32,
    caption_hover: u32,
}

impl Palette {
    fn for_dark(dark: bool) -> Self {
        if dark {
            Self {
                background: 0x111A24,
                paper: 0x17212D,
                top: 0x121D29,
                text: 0xE7EEF6,
                muted: 0x9AAFC4,
                border: 0x30465B,
                accent: 0x79A7D3,
                code: 0x1D2B3A,
                active_tab: 0x263B50,
                search_hit: 0x29445E,
                banner: 0x1B3044,
                frame: 0x30465B,
                caption_hover: 0x263B4E,
            }
        } else {
            Self {
                background: 0xF4F5F7,
                paper: 0xFFFFFF,
                top: 0xFFFFFF,
                text: 0x222327,
                muted: 0x60636D,
                border: 0xE8EAF0,
                accent: 0x505FFF,
                code: 0xF4F6F9,
                active_tab: 0xE9ECFE,
                search_hit: 0xE9F1F8,
                banner: 0xF4F7FA,
                frame: 0xAAB4BE,
                caption_hover: 0xF6F7F9,
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptionButton {
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ControlId {
    EmptyOpen,
    NewTab,
    ToolEdit,
    Theme,
    Match(usize),
    Source(usize),
    Logo,
    Slide(u8),
    FontRow(usize),
    FontTrack,
    Popup(usize),
    Type(u8),
    Replace(bool),
    ToggleReplace,
    TocFold(usize),
    ToolSearch,
    ToolSettings,
    SearchClose,
    FindStep(bool),
    SettingsClose,
    SettingsTab(u8),
    SettingsRow(usize),
    TocLauncher,
    TocClose,
    TocRow(usize),
    Tab(usize),
    TabClose(usize),
    TabPrevious,
    TabNext,
    BannerReload,
    BannerIgnore,
    DynamicHit(usize),
}

#[derive(Clone, Copy)]
enum MotionEase {
    Linear,
    OutCubic,
    InQuad,
}

#[derive(Clone, Copy)]
struct ScalarMotion {
    from: f32,
    to: f32,
    started: Instant,
    duration: Duration,
    ease: MotionEase,
}

impl ScalarMotion {
    fn value(self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return self.to;
        }
        let t = (now.duration_since(self.started).as_secs_f32() / self.duration.as_secs_f32())
            .clamp(0.0, 1.0);
        let eased = match self.ease {
            MotionEase::Linear => t,
            MotionEase::OutCubic => 1.0 - (1.0 - t).powi(3),
            MotionEase::InQuad => t * t,
        };
        self.from + (self.to - self.from) * eased
    }

    fn finished(self, now: Instant) -> bool {
        self.duration.is_zero() || now.duration_since(self.started) >= self.duration
    }
}

#[derive(Default)]
struct InteractionState {
    hot: Option<ControlId>,
    pressed: Option<ControlId>,
    keyboard_focus: Option<ControlId>,
    hover_motions: HashMap<ControlId, ScalarMotion>,
    activation_feedback: Option<(ControlId, Instant)>,
}

#[derive(Clone)]
enum HitAction {
    CopyCode(usize),
    PreviewImage(PathBuf),
    RequestRemoteImage(String),
    ConfirmRemoteImage(String),
    CancelRemoteImage,
    CloseImagePreview,
}

#[derive(Clone)]
struct HitRegion {
    rect: D2D_RECT_F,
    action: HitAction,
}

#[derive(Clone)]
struct CodeBox {
    rect: D2D_RECT_F,
    index: usize,
    limit: f32,
}

#[derive(Clone)]
struct TextHitRegion {
    link_origin: Option<(usize, u32)>,
    rect: D2D_RECT_F,
    layout: IDWriteTextLayout,
    origin_x: f32,
    origin_y: f32,
    global_start_utf16: u32,
    length_utf16: u32,
}

#[derive(Clone, Copy)]
struct ScrollbarMetrics {
    track: D2D_RECT_F,
    thumb: D2D_RECT_F,
    max_scroll: f32,
}

#[derive(Clone, Copy)]
struct TocGeometry {
    panel: D2D_RECT_F,
    rows_top: f32,
    visible_rows: usize,
    max_offset: usize,
    track: Option<D2D_RECT_F>,
    thumb: Option<D2D_RECT_F>,
}

#[derive(Clone, Copy)]
struct TabGeometry {
    start: usize,
    visible: usize,
    tab_left: f32,
    tab_right: f32,
    overflow: bool,
    first_width: f32,
    active_slot: usize,
    passive_width: f32,
}
impl TabGeometry {
    fn offset(self, slot: usize) -> f32 {
        self.passive_width * slot as f32
            + if slot > self.active_slot {
                self.first_width - self.passive_width
            } else {
                0.
            }
    }
    fn slot(self, x: f32) -> Option<usize> {
        if x < self.tab_left || x >= self.tab_right {
            return None;
        }
        (0..self.visible).find(|&slot| x < self.tab_left + self.offset(slot + 1) - 9.)
    }
}

fn toc_scroll_after_wheel(current: usize, max_offset: usize, delta: f32) -> usize {
    let steps = ((delta.abs() / 120.0).max(1.0) as usize) * 3;
    if delta > 0.0 {
        current.saturating_sub(steps)
    } else {
        current.saturating_add(steps).min(max_offset)
    }
}

fn toc_row_index(
    scroll: usize,
    max_offset: usize,
    visible_row: usize,
    visible_rows: usize,
    toc_len: usize,
) -> Option<usize> {
    let row = scroll.min(max_offset).saturating_add(visible_row);
    (visible_row < visible_rows && row < toc_len).then_some(row)
}

fn calculate_tab_geometry(document_count: usize, active: usize, width: f32) -> TabGeometry {
    let origin = air::tab_origin(width);
    let available = (air::tools_start(width) - origin - 48.).max(140.);
    let passive_width = if width < 900. { 132. } else { 154. };
    let overflow =
        document_count > 1 && TAB_WIDTH + (document_count - 1) as f32 * passive_width > available;
    let tab_left = origin + if overflow { 28. } else { 0. };
    let room = available - if overflow { 56. } else { 0. };
    let first_width = TAB_WIDTH.min(room);
    let visible = document_count.min(1 + ((room - first_width) / passive_width).floor() as usize);
    let start = (active + 1)
        .saturating_sub(visible)
        .min(document_count.saturating_sub(visible));
    let mut g = TabGeometry {
        start,
        visible,
        tab_left,
        tab_right: 0.,
        overflow,
        active_slot: active.saturating_sub(start),
        first_width,
        passive_width,
    };
    g.tab_right = tab_left + g.offset(visible);
    g
}

impl HitRegion {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.rect.left && x < self.rect.right && y >= self.rect.top && y < self.rect.bottom
    }
}

struct Formats {
    ui: IDWriteTextFormat,
    nav: IDWriteTextFormat,
    outline: IDWriteTextFormat,
    table: IDWriteTextFormat,
    subtitle: IDWriteTextFormat,
    title: IDWriteTextFormat,
    body: IDWriteTextFormat,
    h1: IDWriteTextFormat,
    h2: IDWriteTextFormat,
    h3: IDWriteTextFormat,
    code: IDWriteTextFormat,
    math: IDWriteTextFormat,
}

fn default_heading(factory: &IDWriteFactory) -> &'static str {
    // Prefer an installed medium cut for CJK headings. Never fetch fonts.
    let medium = unsafe {
        let mut fonts = None;
        let mut index = 0;
        let mut found = BOOL::default();
        let _ = factory.GetSystemFontCollection(&mut fonts, false);
        if let Some(fonts) = fonts {
            let _ = fonts.FindFamilyName(w!("Noto Sans SC"), &mut index, &mut found);
        }
        found.as_bool()
    };
    if medium {
        "Noto Sans SC"
    } else {
        "Microsoft YaHei UI"
    }
}
impl Formats {
    fn new(
        factory: &IDWriteFactory,
        zoom: f32,
        code_wrap: bool,
        style: &Typography,
    ) -> Result<Self> {
        let ui = create_format(factory, "Microsoft YaHei UI", 13.0, false, 20.0, true)?;
        let title = create_format(factory, "Microsoft YaHei UI", 20., true, 30., false)?;
        let heading = match style.heading.as_str() {
            "" => default_heading(factory),
            "@body" => style.body.as_str(),
            other => other,
        };
        let medium = heading == "Noto Sans SC";
        let body = body_format(factory, style, zoom)?;
        let scale = zoom * style.size / 21.25;
        let h1 = create_format(factory, heading, 33.5 * scale, !medium, 46.0 * scale, true)?;
        let h2 = create_format(factory, heading, 25.5 * scale, !medium, 38.0 * scale, true)?;
        let h3 = create_format(factory, heading, 23.0 * scale, !medium, 34.0 * scale, true)?;
        let code = create_format(
            factory,
            "Consolas",
            13.5 * zoom,
            false,
            22.0 * zoom,
            code_wrap,
        )?;
        let math = create_format(
            factory,
            "Cambria Math",
            18.0 * zoom,
            false,
            32.0 * zoom,
            true,
        )?;
        Ok(Self {
            ui,
            nav: create_format(factory, "Microsoft YaHei UI", 16.5, false, 24., false)?,
            outline: create_format(factory, "Microsoft YaHei UI", 14.5, false, 24., false)?,
            subtitle: create_format(
                factory,
                &style.body,
                20. * scale,
                false,
                style.size * style.leading * zoom,
                true,
            )?,
            table: create_format(factory, &style.body, 19. * scale, false, 30. * scale, true)?,
            title,
            body,
            h1,
            h2,
            h3,
            code,
            math,
        })
    }
}

fn body_format(factory: &IDWriteFactory, s: &Typography, z: f32) -> Result<IDWriteTextFormat> {
    create_format(
        factory,
        &s.body,
        s.size * z,
        false,
        s.size * s.leading * z,
        true,
    )
}
fn create_format(
    factory: &IDWriteFactory,
    family: &str,
    size: f32,
    bold: bool,
    line_spacing: f32,
    wrap: bool,
) -> Result<IDWriteTextFormat> {
    let medium = family == "Noto Sans SC";
    let family = wide(family);
    let locale = wide("zh-CN");
    let format = unsafe {
        factory.CreateTextFormat(
            PCWSTR(family.as_ptr()),
            None::<&IDWriteFontCollection>,
            if medium {
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_MEDIUM
            } else if bold {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            },
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            PCWSTR(locale.as_ptr()),
        )?
    };
    unsafe {
        format.SetWordWrapping(if wrap {
            DWRITE_WORD_WRAPPING_WRAP
        } else {
            DWRITE_WORD_WRAPPING_NO_WRAP
        })?;
        format.SetLineSpacing(
            DWRITE_LINE_SPACING_METHOD_UNIFORM,
            line_spacing,
            line_spacing * 0.78,
        )?;
    }
    Ok(format)
}

mod fonts;
mod replace;
mod typography;
mod workspace;
struct AppState {
    desk: workspace::Desk,
    hwnd: HWND,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: Option<ID2D1DCRenderTarget>,
    formats: Formats,
    documents: Vec<Document>,
    active: usize,
    zoom: f32,
    first_paint: Option<u128>,
    started: Instant,
    perf_d2d: u128,
    perf_dwrite: u128,
    perf_formats: u128,
    perf_parse: u128,
    dark: bool,
    toc_open: bool,
    toc_target_open: bool,
    toc_animation: Option<ScalarMotion>,
    toc_active_row: Option<usize>,
    toc_target_feedback: Option<(usize, Instant)>,
    toc_scroll: usize,
    search: SearchState,
    search_control: HWND,
    search_font: HFONT,
    search_ime: HIMC,
    search_brush_light: HBRUSH,
    search_brush_dark: HBRUSH,
    loading_search_text: bool,
    search_composing: bool,
    load_tx: Sender<LoadedDocument>,
    load_rx: Receiver<LoadedDocument>,
    loading_count: usize,
    caption_hover: Option<CaptionButton>,
    caption_pressed: Option<CaptionButton>,
    settings: Settings,
    settings_path: PathBuf,
    settings_open: bool,
    settings_target_open: bool,
    settings_surface_animation: Option<ScalarMotion>,
    settings_page: u8,
    settings_animation: Option<(usize, Instant)>,
    settings_tab_animation: Option<ScalarMotion>,
    interaction: InteractionState,
    animations_enabled: bool,
    mouse_pos: Option<(f32, f32)>,
    hit_regions: Vec<HitRegion>,
    code_boxes: Vec<CodeBox>,
    text_regions: Vec<TextHitRegion>,
    selection_anchor: Option<u32>,
    selection_focus: Option<u32>,
    selecting_text: bool,
    edit_control: HWND,
    edit_font: HFONT,
    editing: bool,
    loading_edit_text: bool,
    editor_refresh_pending: bool,
    toast: Option<(String, Instant)>,
    copied_code: Option<(usize, Instant)>,
    wic: RefCell<Option<IWICImagingFactory>>,
    image_cache: RefCell<Cache<PathBuf, ImageAsset>>,
    math_cache: RefCell<Cache<u64, Option<Rc<VectorFormula>>>>,
    math_geometry: RefCell<GeometryCache>,
    remote_images: HashMap<String, PathBuf>,
    remote_pending: HashSet<String>,
    remote_prompt: Option<String>,
    remote_tx: Sender<RemoteDownload>,
    remote_rx: Receiver<RemoteDownload>,
    preview_image: Option<PathBuf>,
    scrollbar_drag_offset: Option<f32>,
    toc_scrollbar_drag_offset: Option<f32>,
}

impl AppState {
    unsafe fn new(
        paths: Vec<PathBuf>,
        started: Instant,
        settings: Settings,
        settings_path: PathBuf,
    ) -> Result<Self> {
        let d2d: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let perf_d2d = started.elapsed().as_millis();
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let perf_dwrite = started.elapsed().as_millis();
        let formats = Formats::new(&dwrite, 1.0, settings.code_wrap, &settings.typography)?;
        let perf_formats = started.elapsed().as_millis();
        let (mut documents, active) = settings.open_tabs(paths, |path| Document::open(path).ok());
        if settings.remember_positions {
            for document in &mut documents {
                document.restore_position(&settings);
            }
        }
        let perf_parse = started.elapsed().as_millis();
        let (load_tx, load_rx) = mpsc::channel();
        let (remote_tx, remote_rx) = mpsc::channel();
        let mut state = Self {
            desk: Default::default(),
            hwnd: HWND::default(),
            d2d,
            dwrite,
            target: None,
            formats,
            documents,
            active,
            zoom: 1.0,
            first_paint: None,
            started,
            perf_d2d,
            perf_dwrite,
            perf_formats,
            perf_parse,
            dark: settings.dark,
            toc_open: false,
            toc_target_open: false,
            toc_animation: None,
            toc_active_row: None,
            toc_target_feedback: None,
            toc_scroll: 0,
            search: SearchState::default(),
            search_control: HWND::default(),
            search_font: HFONT::default(),
            search_ime: HIMC::default(),
            search_brush_light: HBRUSH::default(),
            search_brush_dark: HBRUSH::default(),
            loading_search_text: false,
            search_composing: false,
            load_tx,
            load_rx,
            loading_count: 0,
            caption_hover: None,
            caption_pressed: None,
            settings,
            settings_path,
            settings_open: false,
            settings_target_open: false,
            settings_surface_animation: None,
            settings_page: 0,
            settings_animation: None,
            settings_tab_animation: None,
            interaction: InteractionState::default(),
            animations_enabled: system_animations_enabled(),
            mouse_pos: None,
            hit_regions: Vec::new(),
            code_boxes: Vec::new(),
            text_regions: Vec::new(),
            selection_anchor: None,
            selection_focus: None,
            selecting_text: false,
            edit_control: HWND::default(),
            edit_font: HFONT::default(),
            editing: false,
            loading_edit_text: false,
            editor_refresh_pending: false,
            toast: None,
            copied_code: None,
            wic: RefCell::new(None),
            image_cache: RefCell::new(Cache::new(64, 96 * 1024 * 1024)),
            math_cache: RefCell::new(Cache::new(256, 256)),
            math_geometry: RefCell::new(GeometryCache::default()),
            remote_images: HashMap::new(),
            remote_pending: HashSet::new(),
            remote_prompt: None,
            remote_tx,
            remote_rx,
            preview_image: None,
            scrollbar_drag_offset: None,
            toc_scrollbar_drag_offset: None,
        };
        state.start_background_loads();
        Ok(state)
    }

    unsafe fn ensure_target(&mut self, hdc: HDC, rect: &RECT) -> Result<&ID2D1DCRenderTarget> {
        if self.target.is_none() {
            let properties = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                ..Default::default()
            };
            let dc = unsafe { self.d2d.CreateDCRenderTarget(&properties)? };
            unsafe {
                use windows::Win32::Graphics::Direct2D::D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE;
                use windows::Win32::Graphics::DirectWrite::{
                    DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                };
                if let Ok(params) = self.dwrite.CreateCustomRenderingParams(
                    1.85,
                    0.35,
                    0.,
                    DWRITE_PIXEL_GEOMETRY_FLAT,
                    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                ) {
                    dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                    dc.SetTextRenderingParams(&params);
                }
            }
            self.target = Some(dc);
        }
        let target = self.target.as_ref().expect("render target initialized");
        unsafe { target.BindDC(hdc, rect)? };
        Ok(target)
    }

    fn active_document_mut(&mut self) -> Option<&mut Document> {
        self.documents.get_mut(self.active)
    }

    fn selection_range(&self) -> Option<(u32, u32)> {
        let anchor = self.selection_anchor?;
        let focus = self.selection_focus?;
        (anchor != focus).then(|| (anchor.min(focus), anchor.max(focus)))
    }

    fn clear_text_selection(&mut self) {
        self.selection_anchor = None;
        self.selection_focus = None;
        self.selecting_text = false;
    }

    fn select_all_preview_text(&mut self) {
        let Some(document) = self.documents.get(self.active) else {
            return;
        };
        let length = document.plain_text.encode_utf16().count() as u32;
        self.selection_anchor = Some(0);
        self.selection_focus = Some(length);
        self.selecting_text = false;
    }

    fn text_position_at(&self, x: f32, y: f32, allow_outside_x: bool) -> Option<u32> {
        let region = self
            .text_regions
            .iter()
            .filter(|region| {
                allow_outside_x || (x >= region.rect.left - 8.0 && x <= region.rect.right + 8.0)
            })
            .min_by(|left, right| {
                let distance = |rect: &D2D_RECT_F| {
                    if y < rect.top {
                        rect.top - y
                    } else if y > rect.bottom {
                        y - rect.bottom
                    } else {
                        0.0
                    }
                };
                let dx = |rect: &D2D_RECT_F| (rect.left - x).max(x - rect.right).max(0.);
                distance(&left.rect)
                    .total_cmp(&distance(&right.rect))
                    .then_with(|| dx(&left.rect).total_cmp(&dx(&right.rect)))
            })?;
        let local_x = (x - region.origin_x).max(0.0);
        let local_y = (y - region.origin_y).max(0.0);
        let mut trailing = BOOL::default();
        let mut inside = BOOL::default();
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            region
                .layout
                .HitTestPoint(local_x, local_y, &mut trailing, &mut inside, &mut metrics)
                .ok()?;
        }
        let local = metrics
            .textPosition
            .saturating_add(if trailing.as_bool() {
                metrics.length
            } else {
                0
            })
            .min(region.length_utf16);
        Some(region.global_start_utf16.saturating_add(local))
    }

    fn selected_plain_text(&self) -> Option<String> {
        let (start, end) = self.selection_range()?;
        let document = self.documents.get(self.active)?;
        let selected = utf16_slice(&document.plain_text, start, end);
        (!selected.is_empty()).then_some(selected)
    }

    fn activate_document(&mut self, index: usize) {
        if index >= self.documents.len() {
            return;
        }
        if self.search.open {
            unsafe { self.close_search() }
        }
        if self.editing {
            if let Err(error) = unsafe { self.sync_editor_to_active() } {
                unsafe { self.show_toast(&error) };
                return;
            }
            let _ = unsafe { ShowWindow(self.edit_control, SW_HIDE) };
        }
        self.desk.focus = false;
        self.active = index;
        self.toc_scroll = 0;
        self.close_toc_immediately();
        self.clear_text_selection();
        self.update_search();
        if self.editing {
            if let Err(error) = unsafe { self.load_active_into_editor() } {
                self.edit_control = HWND::default();
                self.editing = false;
                unsafe { self.show_toast(&error) };
            } else {
                self.show_active_editor();
            }
            self.update_search();
        }
    }

    fn show_active_editor(&mut self) {
        self.reset_source();
        let mut rect = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
        unsafe { self.resize_edit_control(rect.right, rect.bottom) };
        if !self.settings_open {
            self.align_editor();
            let _ = unsafe { ShowWindow(self.edit_control, SW_SHOW) };
            let _ = unsafe { SetFocus(Some(self.edit_control)) };
        }
    }

    fn active_source_from_disk(&mut self) -> std::result::Result<String, String> {
        let document = self
            .documents
            .get_mut(self.active)
            .ok_or_else(|| "没有可编辑的文档".to_string())?;
        let bytes = fs::read(&document.path).map_err(|error| error.to_string())?;
        let source = file_text::decode(&bytes)?;
        if document.load != Load::Complete {
            document.nav.pending = document.anchor();
            document.install_preview(PreparedPreview::parse(&source), self.zoom);
        } else {
            // The disk read may differ from the initial preview. Reconcile once
            // on leaving the first edit session, even if no keys were pressed.
            document.preview_stale = true;
        }
        document.saved_source = Some(source.clone());
        document.disk_baseline = Some(bytes);
        Ok(source)
    }

    fn toggle_theme(&mut self) {
        self.dark = !self.dark;
        self.settings.dark = self.dark;
        unsafe {
            update_dwm_theme(self.hwnd, self.dark);
        }
        self.refresh_theme();
        self.persist_settings();
    }
    fn refresh_theme(&self) {
        for d in &self.documents {
            if !d.editor.is_invalid() {
                chrome::editor_theme(d.editor, self.dark);
            }
        }
        unsafe {
            for field in [self.search_control, self.desk.replacement] {
                if !field.is_invalid() {
                    let _ = InvalidateRect(Some(field), None, false);
                }
            }
            invalidate(self.hwnd);
        }
    }
    fn set_edit_leading(&self, hwnd: HWND) {
        // Exact line height in twips avoids mixed CJK fallback fonts inflating wrapped lines.
        let mut pf = [0u32; 47];
        pf[0] = size_of_val(&pf) as u32;
        pf[1] = 0x100; // PFM_LINESPACING
        let style = &self.settings.typography;
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) }.max(1);
        pf[41] = (style.edit_size * self.zoom * 1.2 * style.edit_leading * 1440. / dpi as f32)
            .round() as u32;
        pf[42] = 4 << 16;
        unsafe {
            SendMessageW(
                hwnd,
                0x400 + 71,
                Some(WPARAM(4)),
                Some(LPARAM(pf.as_ptr() as isize)),
            );
        }
    }

    unsafe fn rebuild_edit_font(&mut self) {
        if !self.edit_font.is_invalid() {
            let _ = unsafe { DeleteObject(self.edit_font.into()) };
        }
        let name = wide(&self.settings.typography.editor);
        self.edit_font = unsafe {
            CreateFontW(
                -(self.settings.typography.edit_size * self.zoom).round() as i32,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                FIXED_PITCH.0 as u32 | FF_MODERN.0 as u32,
                PCWSTR(name.as_ptr()),
            )
        };
        for document in &self.documents {
            if document.editor.is_invalid() || self.edit_font.is_invalid() {
                continue;
            }
            let _format = editor::FormatGuard::begin(document.editor);
            unsafe {
                SendMessageW(
                    document.editor,
                    WM_SETFONT,
                    Some(WPARAM(self.edit_font.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
            self.set_edit_leading(document.editor);
        }
    }

    unsafe fn ensure_edit_control(&mut self) -> std::result::Result<(), String> {
        self.edit_control = self.documents[self.active].editor;
        if !self.edit_control.is_invalid() {
            return Ok(());
        }
        // Load only on first edit, and only from Windows' system directory.
        if unsafe { GetModuleHandleW(w!("Msftedit.dll")) }.is_err() {
            unsafe { LoadLibraryExW(w!("Msftedit.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
                .map_err(|error| error.to_string())?;
        }
        let module = unsafe { GetModuleHandleW(None) }.map_err(|error| error.to_string())?;
        let control = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("RICHEDIT50W"),
                w!(""),
                WS_CHILD
                    | WS_VSCROLL
                    | WINDOW_STYLE((0x08 /* ES_NOOLEDRAGDROP */ | ES_LEFT | ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32),
                1,
                TOP_BAR as i32,
                100,
                100,
                Some(self.hwnd),
                None,
                Some(module.into()),
                None,
            )
        }
        .map_err(|error| error.to_string())?;
        // Give the edit control its own IME context. Depending on the launch
        // keyboard layout, a dynamically created EDIT can otherwise inherit no
        // context and remain unable to enter composition after switching layouts.
        let ime = unsafe { ImmCreateContext() };
        if !ime.is_invalid() {
            let _ = unsafe { ImmAssociateContext(control, ime) };
            self.documents[self.active].editor_ime = ime;
        }
        // Reuse the shared font. A previous editor can still be live while
        // a new control is staged for a transactional reload.
        if self.edit_font.is_invalid() {
            unsafe { self.rebuild_edit_font() };
        }
        unsafe {
            SendMessageW(
                control,
                editor::SET_TEXT_MODE,
                Some(WPARAM(2 | 8 | 32)),
                None,
            );
            SendMessageW(control, editor::SET_UNDO_LIMIT, Some(WPARAM(1000)), None);
            SendMessageW(
                control,
                editor::SET_EVENT_MASK,
                None,
                Some(LPARAM(1 | 0x80000)), // ENM_CHANGE | ENM_SELCHANGE
            );
            if !self.edit_font.is_invalid() {
                SendMessageW(
                    control,
                    WM_SETFONT,
                    Some(WPARAM(self.edit_font.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
            SendMessageW(
                control,
                0x400 + 53, // EM_EXLIMITTEXT
                Some(WPARAM(0)),
                Some(LPARAM(i32::MAX as isize)),
            );
            SendMessageW(
                control,
                EDIT_SET_MARGINS,
                Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)),
                Some(LPARAM(0)),
            );
        }
        self.set_edit_leading(control);
        chrome::editor_theme(control, self.dark);
        self.edit_control = control;
        self.documents[self.active].editor = control;
        Ok(())
    }

    unsafe fn resize_edit_control(&self, width: i32, height: i32) {
        if self.edit_control.is_invalid() {
            return;
        }
        let banner = self
            .documents
            .get(self.active)
            .is_some_and(|doc| doc.external_changed);
        // Keep the native scrollbar at the edge; only inset the wrapped text.
        let p = self.settings.typography.edit_padding as i32;
        let left = self.side_width(width as f32) as i32;
        let top = TOP_BAR as i32 + if banner { BANNER_HEIGHT as i32 } else { 0 };
        let _ = unsafe {
            SetWindowPos(
                self.edit_control,
                None,
                left,
                top,
                (width - left - 1).max(1),
                (height - top - 1).max(1),
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
        let mut rect = RECT::default();
        unsafe {
            if GetClientRect(self.edit_control, &mut rect).is_ok() {
                let p = p.min(((rect.right.min(rect.bottom) - 96) / 2).max(0));
                rect.left = p;
                rect.top = p;
                rect.right -= p;
                rect.bottom -= p;
                SendMessageW(
                    self.edit_control,
                    0xB3,
                    None,
                    Some(LPARAM(std::ptr::from_ref(&rect) as isize)),
                ); // EM_SETRECT
            }
        }
    }

    unsafe fn ensure_search_control(&mut self) -> std::result::Result<(), String> {
        if !self.search_control.is_invalid() {
            return Ok(());
        }
        let module = unsafe { GetModuleHandleW(None) }.map_err(|error| error.to_string())?;
        let control = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WINDOW_STYLE((ES_LEFT | ES_AUTOHSCROLL) as u32),
                0,
                0,
                100,
                30,
                Some(self.hwnd),
                None,
                Some(module.into()),
                None,
            )
        }
        .map_err(|error| error.to_string())?;
        // Keep this native child aligned with the pixel-based Direct2D UI. A
        // separately DPI-scaled font inside a fixed-height field clips at 150%+.
        let search_font_height = -17;
        self.search_font = unsafe {
            CreateFontW(
                search_font_height,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                FF_DONTCARE.0 as u32,
                w!("Microsoft YaHei UI"),
            )
        };
        let ime = unsafe { ImmCreateContext() };
        if !ime.is_invalid() {
            let _ = unsafe { ImmAssociateContext(control, ime) };
            self.search_ime = ime;
        }
        self.search_brush_light = unsafe { CreateSolidBrush(COLORREF(0x00FCF9F7)) };
        self.search_brush_dark = unsafe { CreateSolidBrush(COLORREF(0x002D2620)) };
        let cue = wide("输入搜索内容…");
        unsafe {
            if !self.search_font.is_invalid() {
                SendMessageW(
                    control,
                    WM_SETFONT,
                    Some(WPARAM(self.search_font.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
            SendMessageW(
                control,
                EDIT_SET_MARGINS,
                Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)),
                Some(LPARAM(((6_u32 << 16) | 6_u32) as isize)),
            );
            SendMessageW(
                control,
                EDIT_SET_CUE_BANNER,
                Some(WPARAM(1)),
                Some(LPARAM(cue.as_ptr() as isize)),
            );
        }
        self.search_control = control;
        Ok(())
    }

    unsafe fn position_search_control(&self, width: i32) {
        if self.search_control.is_invalid() {
            return;
        }
        let panel = search_panel_rect(width as f32, TOP_BAR);
        if self.desk.replacing {
            unsafe {
                let _ = SetWindowPos(
                    self.desk.replacement,
                    Some(HWND_TOP),
                    (panel.left + 8.) as i32,
                    (replace::row(panel).top + 8.) as i32,
                    (panel.right - panel.left - 16.) as i32,
                    24,
                    SWP_NOACTIVATE,
                );
            }
        }
        let _ = unsafe {
            SetWindowPos(
                self.search_control,
                Some(HWND_TOP),
                (panel.left + 8.) as i32,
                (panel.top + 8.) as i32,
                (panel.right - panel.left - 16.) as i32,
                24,
                SWP_NOACTIVATE,
            )
        };
    }

    fn search_seed(&self) -> Option<(String, u32)> {
        if self.search.open {
            return None;
        }
        let doc = self.documents.get(self.active)?;
        let (source, start, end) = if self.editing {
            let r = unsafe { editor::selection(self.edit_control) };
            (doc.draft.as_deref()?, r.start as u32, r.end as u32)
        } else {
            let (start, end) = self.selection_range()?;
            (doc.plain_text.as_str(), start, end)
        };
        Some((search::selected(source, start, end)?, start))
    }

    unsafe fn open_search(&mut self) {
        let seed = self.search_seed();
        unsafe { self.open_search_from(seed) }
    }

    unsafe fn open_search_from(&mut self, seed: Option<(String, u32)>) {
        if self.documents.is_empty() {
            return;
        }
        if self.desk.focus {
            self.set_focus_mode(false)
        }
        self.hide_replace();
        if unsafe { self.ensure_search_control() }.is_err() {
            unsafe { self.show_toast("无法创建搜索输入框") };
            return;
        }
        self.close_settings_immediately();
        let previous = self.search.open.then_some(self.search.current);
        let position = seed.map(|(query, start)| {
            self.search.query = query;
            start
        });
        self.search.open = true;
        self.update_search();
        if let Some(start) = position {
            let doc = &self.documents[self.active];
            self.search.current = if self.editing {
                self.search
                    .editor_matches
                    .binary_search_by_key(&(start as i32), |r| r.start)
                    .ok()
            } else {
                search::selected_hit(&self.search.matches, &doc.blocks, &doc.plain_offsets, start)
            }
            .unwrap_or(0);
        } else if let Some(i) = previous
            && i < self.search.len()
        {
            self.search.current = i;
        }
        let mut rect = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
        unsafe { self.position_search_control(rect.right) };
        if self.editing {
            unsafe { self.resize_edit_control(rect.right, rect.bottom) };
        }
        self.interaction.keyboard_focus = None;
        let query = wide(&self.search.query);
        self.loading_search_text = true;
        let _ = unsafe { SetWindowTextW(self.search_control, PCWSTR(query.as_ptr())) };
        self.loading_search_text = false;
        let _ = unsafe { ShowWindow(self.search_control, SW_SHOW) };
        let _ = unsafe { SetFocus(Some(self.search_control)) };
        unsafe {
            SendMessageW(
                self.search_control,
                EDIT_SET_SELECTION,
                Some(WPARAM(0)),
                Some(LPARAM(-1)),
            );
        }
        self.jump_to_search_result(rect.right.max(1) as f32);
    }

    unsafe fn close_search(&mut self) {
        let was_open = self.search.open;
        self.hide_replace();
        self.search.open = false;
        self.search.source = Vec::new();
        self.search_composing = false;
        if was_open && !self.editing && self.toc_open {
            let mut rect = RECT::default();
            let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
            self.sync_toc_active_to_scroll(rect.right as f32);
        }
        if !self.search_control.is_invalid() {
            let _ = unsafe { ShowWindow(self.search_control, SW_HIDE) };
        }
        let focus = if self.editing {
            self.edit_control
        } else {
            self.hwnd
        };
        let _ = unsafe { SetFocus(Some(focus)) };
        if self.editing {
            if was_open {
                self.sync_caret(true);
            }
            let mut rect = RECT::default();
            let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
            unsafe { self.resize_edit_control(rect.right, rect.bottom) };
        }
    }

    unsafe fn open_settings(&mut self) {
        if self.settings_open || self.remote_prompt.is_some() || self.preview_image.is_some() {
            return;
        }
        self.desk.fonts.close();
        self.settings_animation = None;
        let now = Instant::now();
        let from = self.settings_surface_progress_at(now);
        self.settings_open = true;
        self.interaction.keyboard_focus = None;
        self.settings_page = 0;
        self.settings_tab_animation = None;
        self.desk.toggles = [
            self.dark,
            self.settings.restore_session,
            self.settings.remember_positions,
            self.settings.code_wrap,
        ];
        self.desk.style = Some(self.settings.typography.clone());
        if self.settings.typography.width > 0. {
            self.desk.fixed_width = self.settings.typography.width
        } else if self.desk.fixed_width == 0. {
            self.desk.fixed_width = 996.
        }
        self.settings_target_open = true;
        self.settings_surface_animation = Some(ScalarMotion {
            from,
            to: 1.0,
            started: now,
            duration: if self.animations_enabled {
                Duration::from_millis((140.0 * (1.0 - from)) as u64)
            } else {
                Duration::ZERO
            },
            ease: MotionEase::OutCubic,
        });
        if self.search.open {
            unsafe { self.close_search() };
        }
        let _ = unsafe { SetFocus(Some(self.hwnd)) };
        if self.editing {
            self.desk.edit_backdrop = self
                .target
                .as_ref()
                .and_then(|t| typography::editor_backdrop(t, self.edit_control));
            let _ = unsafe { ShowWindow(self.edit_control, SW_HIDE) };
        }
        unsafe { self.ensure_ui_motion_timer() };
    }

    unsafe fn close_settings(&mut self) {
        self.desk.slider = None;
        self.desk.fonts.close();
        self.interaction.keyboard_focus = None;
        if self.settings_open {
            let now = Instant::now();
            let from = self.settings_surface_progress_at(now);
            self.settings_target_open = false;
            self.settings_surface_animation = Some(ScalarMotion {
                from,
                to: 0.0,
                started: now,
                duration: if self.animations_enabled {
                    Duration::from_millis((100.0 * from) as u64)
                } else {
                    Duration::ZERO
                },
                ease: MotionEase::InQuad,
            });
            let _ = unsafe { SetFocus(Some(self.hwnd)) };
            unsafe { self.ensure_ui_motion_timer() };
        }
    }

    fn close_settings_immediately(&mut self) {
        self.desk.edit_backdrop = None;
        self.desk.fonts.close();
        self.desk.slider = None;
        self.desk.style = None;
        self.settings_open = false;
        self.settings_target_open = false;
        self.settings_surface_animation = None;
        if self.editing {
            let _ = unsafe { ShowWindow(self.edit_control, SW_SHOW) };
        }
    }

    fn settings_surface_progress_at(&self, now: Instant) -> f32 {
        self.settings_surface_animation
            .map_or(if self.settings_open { 1.0 } else { 0.0 }, |motion| {
                motion.value(now)
            })
    }

    fn settings_surface_progress(&self) -> f32 {
        self.settings_surface_progress_at(Instant::now())
    }

    fn sync_search_query(&mut self) {
        if self.search_control.is_invalid() {
            return;
        }
        let length = unsafe { GetWindowTextLengthW(self.search_control) };
        if length < 0 {
            return;
        }
        let mut buffer = vec![0_u16; length as usize + 1];
        let copied = unsafe { GetWindowTextW(self.search_control, &mut buffer) };
        self.search.query = String::from_utf16_lossy(&buffer[..copied as usize]);
        self.update_search();
        let mut rect = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
        self.jump_to_search_result(rect.right.max(1) as f32);
    }

    unsafe fn open_toc(&mut self) {
        let now = Instant::now();
        let from = self.toc_animation_progress_at(now);
        self.toc_open = true;
        self.toc_target_open = true;
        self.resize_source();
        if self.editing {
            self.sync_caret(true);
        }
        self.toc_animation = Some(ScalarMotion {
            from,
            to: 1.0,
            started: now,
            duration: if self.animations_enabled {
                Duration::from_millis((140.0 * (1.0 - from)) as u64)
            } else {
                Duration::ZERO
            },
            ease: MotionEase::OutCubic,
        });
        unsafe { self.ensure_ui_motion_timer() };
    }

    unsafe fn close_toc(&mut self) {
        if self.toc_open {
            let now = Instant::now();
            let from = self.toc_animation_progress_at(now);
            self.toc_target_open = false;
            self.toc_animation = Some(ScalarMotion {
                from,
                to: 0.0,
                started: now,
                duration: if self.animations_enabled {
                    Duration::from_millis((100.0 * from) as u64)
                } else {
                    Duration::ZERO
                },
                ease: MotionEase::InQuad,
            });
            unsafe { self.ensure_ui_motion_timer() };
        }
    }

    fn close_toc_immediately(&mut self) {
        self.toc_open = false;
        self.toc_target_open = false;
        self.toc_animation = None;
        self.toc_active_row = None;
        if matches!(self.interaction.keyboard_focus, Some(ControlId::TocRow(_))) {
            self.interaction.keyboard_focus = None;
        }
    }

    fn toc_animation_progress(&self) -> f32 {
        self.toc_animation_progress_at(Instant::now())
    }

    fn toc_animation_progress_at(&self, now: Instant) -> f32 {
        self.toc_animation
            .map_or(if self.toc_open { 1.0 } else { 0.0 }, |motion| {
                motion.value(now)
            })
    }

    unsafe fn ensure_ui_motion_timer(&self) {
        unsafe {
            SetTimer(
                Some(self.hwnd),
                UI_MOTION_TIMER,
                UI_MOTION_INTERVAL_MS,
                None,
            )
        };
    }

    fn control_hover_amount(&self, control: ControlId) -> f32 {
        let now = Instant::now();
        self.interaction.hover_motions.get(&control).map_or_else(
            || {
                if self.interaction.hot == Some(control) {
                    1.0
                } else {
                    0.0
                }
            },
            |motion| motion.value(now),
        )
    }

    fn control_feedback_amount(&self, control: ControlId) -> f32 {
        self.interaction
            .activation_feedback
            .filter(|(target, _)| *target == control)
            .map_or(0.0, |(_, started)| {
                let t = (started.elapsed().as_secs_f32() / 0.20).clamp(0.0, 1.0);
                (1.0 - t) * (1.0 - t)
            })
    }

    unsafe fn set_hot_control(&mut self, next: Option<ControlId>) {
        let previous = self.interaction.hot;
        if previous == next {
            return;
        }
        let now = Instant::now();
        for (control, to, millis) in previous
            .into_iter()
            .map(|control| (control, 0.0, 70_u64))
            .chain(next.into_iter().map(|control| (control, 1.0, 80_u64)))
        {
            let from = self.interaction.hover_motions.get(&control).map_or(
                if previous == Some(control) { 1.0 } else { 0.0 },
                |motion| motion.value(now),
            );
            self.interaction.hover_motions.insert(
                control,
                ScalarMotion {
                    from,
                    to,
                    started: now,
                    duration: if self.animations_enabled {
                        Duration::from_millis(millis)
                    } else {
                        Duration::ZERO
                    },
                    ease: MotionEase::Linear,
                },
            );
        }
        self.interaction.hot = next;
        unsafe { self.ensure_ui_motion_timer() };
    }

    unsafe fn start_activation_feedback(&mut self, control: ControlId) {
        self.interaction.activation_feedback = Some((control, Instant::now()));
        unsafe { self.ensure_ui_motion_timer() };
    }

    unsafe fn show_toast(&mut self, message: impl Into<String>) {
        self.toast = Some((message.into(), Instant::now()));
        unsafe { self.ensure_ui_motion_timer() };
    }

    fn update_ui_motions(&mut self) -> bool {
        let now = Instant::now();
        self.interaction
            .hover_motions
            .retain(|_, motion| !motion.finished(now));
        if self
            .interaction
            .activation_feedback
            .is_some_and(|(_, started)| started.elapsed() >= Duration::from_millis(200))
        {
            self.interaction.activation_feedback = None;
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, started)| started.elapsed() >= Duration::from_millis(1460))
        {
            self.toast = None;
        }
        if self
            .toc_target_feedback
            .is_some_and(|(_, started)| started.elapsed() >= Duration::from_millis(650))
        {
            self.toc_target_feedback = None;
        }
        if self
            .settings_tab_animation
            .is_some_and(|motion| motion.finished(now))
        {
            self.settings_tab_animation = None;
        }
        if self
            .settings_surface_animation
            .is_some_and(|motion| motion.finished(now))
        {
            self.settings_surface_animation = None;
            if !self.settings_target_open {
                self.settings_open = false;
                self.desk.edit_backdrop = None;
                self.desk.style = None;
                if self.editing {
                    let _ = unsafe { ShowWindow(self.edit_control, SW_SHOW) };
                    let _ = unsafe { SetFocus(Some(self.edit_control)) };
                }
            }
        }
        if self
            .settings_animation
            .is_some_and(|(_, started)| started.elapsed() >= Duration::from_millis(160))
        {
            self.settings_animation = None;
        }
        if self
            .toc_animation
            .is_some_and(|motion| motion.finished(now))
        {
            self.toc_animation = None;
            if !self.toc_target_open {
                self.toc_open = false;
                self.resize_source();
            }
        }
        self.desk.popup.as_ref().is_some_and(|p| p.moving())
            || (self.animations_enabled && self.desk.fonts.opacity() < 1.)
            || self.toc_animation.is_some()
            || self.settings_animation.is_some()
            || self.settings_surface_animation.is_some()
            || self.settings_tab_animation.is_some()
            || !self.interaction.hover_motions.is_empty()
            || self.interaction.activation_feedback.is_some()
            || self.toast.is_some()
            || self.toc_target_feedback.is_some()
    }

    unsafe fn load_active_into_editor(&mut self) -> std::result::Result<(), String> {
        if !self.documents[self.active].editor.is_invalid() {
            self.edit_control = self.documents[self.active].editor;
            return Ok(());
        }
        let source = if let Some(draft) = self
            .documents
            .get(self.active)
            .and_then(|document| document.draft.clone())
        {
            draft
        } else {
            let source = self.active_source_from_disk()?;
            if let Some(document) = self.documents.get_mut(self.active) {
                document.draft = Some(source.clone());
            }
            source
        };
        unsafe { self.ensure_edit_control()? };
        let display = source.replace('\n', "\r\n");
        let encoded = wide(&display);
        self.loading_edit_text = true;
        let result = unsafe { SetWindowTextW(self.edit_control, PCWSTR(encoded.as_ptr())) };
        self.loading_edit_text = false;
        if result.is_err()
            || !unsafe { editor::text(self.edit_control) }
                .is_ok_and(|s| file_text::normalize(&s) == source)
        {
            unsafe { release_document_editor(&mut self.documents[self.active]) };
            self.edit_control = HWND::default();
            return Err("编辑器无法完整载入文件，已保留原文".into());
        }
        unsafe {
            SendMessageW(
                self.edit_control,
                EDIT_SET_MODIFY,
                Some(WPARAM(0)),
                Some(LPARAM(0)),
            );
        }
        Ok(())
    }

    unsafe fn sync_editor_to_active(&mut self) -> std::result::Result<(), String> {
        if !self.editing || self.edit_control.is_invalid() {
            return Ok(());
        }
        unsafe { self.refresh_editor_state()? };
        self.documents[self.active].refresh_preview(self.zoom);
        if self.desk.source.pending {
            self.update_source();
        }
        self.capture_editor_anchor();
        self.update_search();
        Ok(())
    }

    unsafe fn refresh_editor_state(&mut self) -> std::result::Result<(), String> {
        if !self.editing || self.edit_control.is_invalid() {
            return Ok(());
        }
        let source = file_text::normalize(&unsafe { editor::text(self.edit_control)? });
        if let Some(document) = self.documents.get_mut(self.active)
            && document.update_draft(source)
        {
            self.desk.source.pending = true;
            self.search.source.clear();
        }
        Ok(())
    }

    unsafe fn toggle_edit_mode(&mut self) -> std::result::Result<(), String> {
        self.desk.focus = false;
        if self.documents.is_empty() {
            return Ok(());
        }
        if self.editing {
            unsafe {
                self.sync_editor_to_active()?;
                self.close_search();
            };
            self.editing = false;
            self.close_toc_immediately();
            self.reset_source();
            let _ = unsafe { ShowWindow(self.edit_control, SW_HIDE) };
            let _ = unsafe { SetFocus(Some(self.hwnd)) };
        } else {
            self.clear_text_selection();
            self.close_toc_immediately();
            self.close_settings_immediately();
            unsafe { self.close_search() };
            unsafe { self.load_active_into_editor()? };
            self.editing = true;
            self.reset_source();
            let mut rect = RECT::default();
            unsafe { GetClientRect(self.hwnd, &mut rect) }.map_err(|error| error.to_string())?;
            unsafe { self.resize_edit_control(rect.right, rect.bottom) };
            self.align_editor();
            let _ = unsafe { ShowWindow(self.edit_control, SW_SHOW) };
            let _ = unsafe { SetFocus(Some(self.edit_control)) };
        }
        self.update_search();
        // Hiding the editor invalidates only its own area. The full preview,
        // including the outline and the restored anchor, must repaint together.
        unsafe { invalidate(self.hwnd) };
        Ok(())
    }

    unsafe fn save_active_draft(&mut self) -> std::result::Result<(), String> {
        unsafe { self.save_document(self.active, false) }.map(|_| ())
    }

    unsafe fn save_document(
        &mut self,
        index: usize,
        mut save_as: bool,
    ) -> std::result::Result<bool, String> {
        if self.documents.is_empty() {
            return Ok(true);
        }
        if self.editing && index == self.active {
            // Ctrl+S needs current text, not a new preview, outline or search.
            unsafe { self.refresh_editor_state()? };
        }
        let Some(document) = self.documents.get(index) else {
            return Ok(true);
        };
        save_as |= document.path.as_os_str().is_empty();
        if !save_as && document.save_status != SaveStatus::Dirty {
            return Ok(true);
        }
        let from_disk = document.draft.is_none();
        let (source, bytes) = if let Some(source) = &document.draft {
            let bytes = file_text::encode(
                source,
                document.saved_source.as_deref(),
                document.disk_baseline.as_deref(),
            );
            (source.clone(), bytes)
        } else {
            let bytes = fs::read(&document.path).map_err(|e| e.to_string())?;
            (file_text::decode(&bytes)?, bytes)
        };
        let mut target = document.path.clone();
        // Capture the version we are asking to overwrite before showing the
        // dialog. A subsequent change while it is open must fail the final check.
        let mut expected = if save_as {
            None
        } else {
            fs::read(&target).ok()
        };
        if !save_as && (expected.is_none() || expected != document.disk_baseline) {
            let choice = unsafe {
                MessageBoxW(
                    Some(self.hwnd),
                    w!(
                        "磁盘文件已被其他程序修改或删除。\n是：覆盖磁盘版本\n否：另存为\n取消：保留修改并返回"
                    ),
                    APP_TITLE,
                    MB_YESNOCANCEL | MB_ICONWARNING | MB_DEFBUTTON3,
                )
            };
            if choice != IDYES && choice != IDNO {
                return Ok(false);
            }
            save_as = choice == IDNO;
        }
        if save_as {
            let Some(path) = (unsafe { save_dialog(self.hwnd, &target) }) else {
                return Ok(false);
            };
            target = path;
            if self
                .documents
                .iter()
                .enumerate()
                .any(|(other, doc)| other != index && same_file(&doc.path, &target))
            {
                return Err("目标文件已在其他标签中打开，请选择其他文件名".into());
            }
            expected = fs::read(&target).ok();
        }
        editor::write_atomic(&target, &bytes, expected.as_deref())?;
        if let Some(document) = self.documents.get_mut(index) {
            if from_disk {
                // A background load still refers to the old path after Save As.
                document.nav.pending = document.anchor();
                document.install_preview(PreparedPreview::parse(&source), self.zoom);
            }
            self.desk.closed.forget(&target);
            document.path = target;
            document.title = document
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            document.draft = Some(source.clone());
            document.saved_source = Some(source);
            document.disk_baseline = Some(bytes);
            document.ever_saved = true;
            document.save_status = SaveStatus::Saved;
            document.modified = fs::metadata(&document.path)
                .and_then(|metadata| metadata.modified())
                .ok();
            document.external_changed = false;
        }
        if from_disk && index == self.active {
            self.clear_text_selection();
            self.update_search();
        }
        if !self.documents[index].editor.is_invalid() {
            unsafe {
                SendMessageW(
                    self.documents[index].editor,
                    EDIT_SET_MODIFY,
                    Some(WPARAM(0)),
                    Some(LPARAM(0)),
                );
            }
        }
        if self.editing {
            let mut rect = RECT::default();
            let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
            unsafe { self.resize_edit_control(rect.right, rect.bottom) };
            if self.search.open {
                unsafe { self.position_search_control(rect.right) };
            }
        }
        unsafe { invalidate(self.hwnd) };
        Ok(true)
    }

    fn start_background_loads(&mut self) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let was_idle = self.loading_count == 0;
        while let Some(index) =
            progressive::next(&self.documents, self.active, self.loading_count, |d| {
                d.load == Load::Waiting
            })
        {
            let doc = &mut self.documents[index];
            let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            doc.load = Load::Running(id);
            let sender = self.load_tx.clone();
            let path = doc.path.clone();
            let modified = doc.modified;
            let worker = thread::Builder::new().spawn(move || {
                let preview = progressive::read(&path, modified).ok().map(|bytes| {
                    let source = file_text::preview(&bytes, false);
                    PreparedPreview::parse(&source)
                });
                let _ = sender.send(LoadedDocument { id, preview });
            });
            if worker.is_ok() {
                self.loading_count += 1;
            } else {
                doc.load = Load::Failed;
                doc.external_changed = true;
                doc.nav.fragment = None;
                doc.pending_end = false;
            }
        }
        // Startup installs the first timer after creating the window.
        if was_idle && self.loading_count != 0 && !self.hwnd.is_invalid() {
            unsafe {
                SetTimer(
                    Some(self.hwnd),
                    BACKGROUND_LOAD_TIMER,
                    BACKGROUND_LOAD_INTERVAL_MS,
                    None,
                );
            }
        }
    }

    fn load_image(&self, target: &ID2D1DCRenderTarget, path: &Path) -> Option<ImageAsset> {
        if let Some(asset) = self.image_cache.borrow_mut().get(path) {
            return Some(asset.clone());
        }
        let factory = if let Some(factory) = self.wic.borrow().as_ref() {
            factory.clone()
        } else {
            let created: IWICImagingFactory = unsafe {
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?
            };
            *self.wic.borrow_mut() = Some(created.clone());
            created
        };
        let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let decoder = unsafe {
            factory
                .CreateDecoderFromFilename(
                    PCWSTR(path_wide.as_ptr()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnLoad,
                )
                .ok()?
        };
        let frame = unsafe { decoder.GetFrame(0).ok()? };
        let (mut width, mut height) = (0, 0);
        unsafe { frame.GetSize(&mut width, &mut height).ok()? };
        let (w, h) = cache::image_size(width, height, unsafe { target.GetMaximumBitmapSize() })?;
        let source: IWICBitmapSource = if (w, h) == (width, height) {
            frame.into()
        } else {
            let scaler = unsafe { factory.CreateBitmapScaler().ok()? };
            unsafe {
                scaler
                    .Initialize(&frame, w, h, WICBitmapInterpolationModeFant)
                    .ok()?
            };
            scaler.into()
        };
        let converter = unsafe { factory.CreateFormatConverter().ok()? };
        unsafe {
            converter
                .Initialize(
                    &source,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None::<&IWICPalette>,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
        }
        let bitmap = unsafe { target.CreateBitmapFromWicBitmap(&converter, None).ok()? };
        let size = unsafe { bitmap.GetSize() };
        let asset = ImageAsset {
            bitmap,
            width: size.width.max(1.0),
            height: size.height.max(1.0),
        };
        self.image_cache.borrow_mut().insert(
            path.to_owned(),
            asset.clone(),
            w as usize * h as usize * 4,
        );
        Some(asset)
    }

    fn load_math(&self, source: &str) -> Option<Rc<VectorFormula>> {
        let mut hasher = DefaultHasher::new();
        source.hash(&mut hasher);
        self.dark.hash(&mut hasher);
        let key = hasher.finish();
        if let Some(formula) = self.math_cache.borrow_mut().get(&key) {
            return formula.clone();
        }
        let formula = VectorFormula::new(source, self.dark).ok().map(Rc::new);
        self.math_cache.borrow_mut().insert(key, formula.clone(), 1);
        formula
    }

    fn queue_remote_image(&mut self, url: String) {
        if !self.remote_pending.insert(url.clone()) {
            return;
        }
        let mut hasher = DefaultHasher::new();
        url.hash(&mut hasher);
        let path = std::env::temp_dir().join(format!(
            "MarkDown-remote-image-{:016x}.cache",
            hasher.finish()
        ));
        let sender = self.remote_tx.clone();
        thread::spawn(move || {
            let script = "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -UseBasicParsing -Uri $args[0] -OutFile $args[1]";
            let success = Command::new("powershell.exe")
                .args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    script,
                ])
                .arg(&url)
                .arg(&path)
                .status()
                .is_ok_and(|status| status.success());
            let accepted = success
                && fs::metadata(&path).is_ok_and(|metadata| metadata.len() <= 25 * 1024 * 1024);
            if !accepted {
                let _ = fs::remove_file(&path);
            }
            let _ = sender.send(RemoteDownload {
                url,
                path: accepted.then_some(path),
            });
        });
    }

    fn finish_remote_images(&mut self) -> bool {
        let mut changed = false;
        while let Ok(download) = self.remote_rx.try_recv() {
            changed = true;
            self.remote_pending.remove(&download.url);
            if let Some(path) = download.path {
                self.remote_images.insert(download.url, path);
                unsafe { self.show_toast("远程图片已加载") };
            } else {
                unsafe { self.show_toast("远程图片加载失败") };
            }
        }
        changed
    }

    fn finish_background_loads(&mut self) -> bool {
        let mut active_changed = false;
        let mut repaint = false;
        while let Ok(message) = self.load_rx.try_recv() {
            self.loading_count = self.loading_count.saturating_sub(1);
            let Some((index, document)) = self
                .documents
                .iter_mut()
                .enumerate()
                .find(|(_, d)| d.load == Load::Running(message.id))
            else {
                continue;
            };
            let active = index == self.active;
            repaint |= active;
            if let Some(preview) = message.preview {
                if document.nav.pending.is_none() && !document.pending_end {
                    document.nav.pending = document.anchor();
                }
                document.install_preview(preview, self.zoom);
                // A change detected while parsing must stay visible until the
                // user chooses to ignore or reload it.
                if let Some(fragment) = document.nav.fragment.take()
                    && !document.seek_fragment(fragment)
                    && active
                {
                    unsafe { self.show_toast("未找到链接指向的标题") };
                }
                active_changed |= active;
            } else {
                document.load = Load::Failed;
                document.nav.fragment = None;
                document.pending_end = false;
                document.external_changed = true;
                if active {
                    unsafe {
                        self.show_toast("全文加载失败，已保留预览，请重新加载");
                    }
                }
            }
        }
        self.start_background_loads();
        if active_changed {
            let current = self.search.matches.get(self.search.current).copied();
            self.update_search();
            if let Some(hit) = current
                && let Ok(index) = self
                    .search
                    .matches
                    .binary_search_by_key(&(hit.block, hit.start), |h| (h.block, h.start))
            {
                self.search.current = index;
            }
        }
        repaint
    }

    fn open_document(&mut self, path: PathBuf) {
        if let Some(index) = self
            .documents
            .iter()
            .position(|doc| same_file(&doc.path, &path))
        {
            self.activate_document(index);
            return;
        }
        if let Ok(mut document) = Document::open(path) {
            self.desk.closed.forget(&document.path);
            document.restore_position(&self.settings);
            self.documents.push(document);
            self.activate_document(self.documents.len() - 1);
            self.start_background_loads();
        } else {
            unsafe { self.show_toast("无法打开文件") }
        }
    }

    unsafe fn new_document(&mut self) -> std::result::Result<(), String> {
        if self.editing {
            unsafe { self.sync_editor_to_active()? };
        }
        let number = (1..)
            .find(|number| {
                !self
                    .documents
                    .iter()
                    .any(|doc| doc.title == format!("未命名 {number}"))
            })
            .unwrap_or(1);
        self.documents.push(Document::untitled(number));
        self.activate_document(self.documents.len() - 1);
        if !self.editing {
            unsafe { self.toggle_edit_mode()? };
        }
        unsafe { invalidate(self.hwnd) };
        Ok(())
    }

    unsafe fn confirm_close_document(&mut self, index: usize) -> std::result::Result<bool, String> {
        if self.documents[index].save_status != SaveStatus::Dirty {
            return Ok(true);
        }
        let prompt = wide(&format!(
            "是否保存“{}”的修改？\n是：保存\n否：不保存\n取消：返回",
            self.documents[index].title
        ));
        match unsafe {
            MessageBoxW(
                Some(self.hwnd),
                PCWSTR(prompt.as_ptr()),
                APP_TITLE,
                MB_YESNOCANCEL | MB_ICONWARNING | MB_DEFBUTTON3,
            )
        } {
            IDYES => unsafe { self.save_document(index, false) },
            IDNO => Ok(true),
            _ => Ok(false),
        }
    }

    fn close_document(&mut self, index: usize) {
        if index >= self.documents.len() {
            return;
        }
        if self.editing
            && let Err(error) = unsafe { self.sync_editor_to_active() }
        {
            unsafe { self.show_toast(&error) };
            return;
        }
        match unsafe { self.confirm_close_document(index) } {
            Ok(true) => (),
            Ok(false) => return,
            Err(error) => {
                unsafe { self.show_toast(&error) };
                return;
            }
        }
        if self.search.open {
            unsafe {
                self.close_search();
            }
        }
        unsafe { release_document_editor(&mut self.documents[index]) };
        self.documents[index].remember(&mut self.settings);
        let closed = self.documents.remove(index);
        self.desk.closed.remember(&closed.path, index);
        if self.documents.is_empty() {
            self.image_cache.borrow_mut().clear();
            self.math_cache.borrow_mut().clear();
            self.desk.focus = false;
            self.editing = false;
            self.edit_control = HWND::default();
            self.reset_source();
            unsafe { self.close_search() }
            self.active = 0;
        } else if self.active >= self.documents.len() {
            self.active = self.documents.len() - 1;
        } else if index < self.active {
            self.active -= 1;
        }
        self.toc_scroll = 0;
        self.close_toc_immediately();
        if self.editing {
            if let Err(error) = unsafe { self.load_active_into_editor() } {
                self.edit_control = HWND::default();
                self.editing = false;
                unsafe { self.show_toast(&error) };
            } else {
                self.reset_source();
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
                unsafe { self.resize_edit_control(rect.right, rect.bottom) };
                let _ = unsafe { ShowWindow(self.edit_control, SW_SHOW) };
                let _ = unsafe { SetFocus(Some(self.edit_control)) };
            }
        }
        self.update_search();
    }

    fn check_external_changes(&mut self) -> bool {
        let mut changed = false;
        for document in &mut self.documents {
            if document.path.as_os_str().is_empty() {
                continue;
            }
            let current = fs::metadata(&document.path)
                .and_then(|metadata| metadata.modified())
                .ok();
            if current != document.modified {
                changed |= !document.external_changed;
                document.external_changed = true;
            }
        }
        changed
    }

    fn reload_active_document(&mut self) -> std::result::Result<(), String> {
        // EN_CHANGE is deferred. Include the last keystroke in the decision.
        unsafe { self.refresh_editor_state()? };
        let Some(current) = self.documents.get(self.active) else {
            return Ok(());
        };
        let path = current.path.clone();
        let dirty = current.save_status == SaveStatus::Dirty;
        if dirty {
            if unsafe {
                MessageBoxW(
                    Some(self.hwnd),
                    w!("当前文档有未保存的修改。重新加载将丢弃这些修改，是否继续？"),
                    APP_TITLE,
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                )
            } != IDYES
            {
                return Ok(());
            }
            if self
                .documents
                .get(self.active)
                .is_none_or(|d| d.path != path)
            {
                return Ok(());
            }
        }
        let mut replacement = Document::read(&path, self.editing || dirty)
            .map_err(|error| format!("重载失败，已保留当前内容。{error}"))?;
        replacement.scroll = self.documents[self.active].scroll;
        let mut old = std::mem::replace(&mut self.documents[self.active], replacement);
        if self.editing
            && let Err(error) = unsafe { self.load_active_into_editor() }
        {
            unsafe { release_document_editor(&mut self.documents[self.active]) };
            self.edit_control = old.editor;
            self.documents[self.active] = old;
            return Err(error);
        }
        // Keep the old native undo stack alive until the new read-back passed.
        self.documents[self.active].nav.pending = old.anchor();
        unsafe { release_document_editor(&mut old) };
        self.search.source.clear();
        self.image_cache.borrow_mut().clear();
        self.clear_text_selection();
        self.toc_scroll = 0;
        self.desk.pending_match = None;
        if self.editing {
            self.show_active_editor();
        } else {
            self.edit_control = HWND::default();
        }
        self.start_background_loads();
        self.update_search();
        Ok(())
    }

    fn ignore_active_change(&mut self) {
        if let Some(document) = self.documents.get_mut(self.active) {
            document.modified = fs::metadata(&document.path)
                .and_then(|metadata| metadata.modified())
                .ok();
            document.external_changed = false;
        }
        if self.editing {
            let mut rect = RECT::default();
            let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
            unsafe { self.resize_edit_control(rect.right, rect.bottom) };
            if self.search.open {
                unsafe { self.position_search_control(rect.right) };
            }
        }
    }

    fn update_search(&mut self) {
        self.desk.match_scroll = 0;
        self.search.matches.clear();
        self.search.editor_matches.clear();
        self.search.current = 0;
        if !self.search.open {
            return;
        }
        if self.search.query.is_empty() {
            return;
        }
        if self.editing {
            self.search.editor_matches =
                unsafe { editor::find_all(self.edit_control, &self.search.query) };
            if self.search.source.is_empty()
                && !self.search.editor_matches.is_empty()
                && let Some(draft) = self
                    .documents
                    .get(self.active)
                    .and_then(|d| d.draft.as_deref())
            {
                self.search.source.extend(draft.encode_utf16());
            }
        } else if let Some(document) = self.documents.get(self.active) {
            self.search.matches = search::find(&document.blocks, &self.search.query);
        }
    }

    fn next_search_result(&mut self) {
        if self.search.len() != 0 {
            self.search.current = (self.search.current + 1) % self.search.len();
        }
    }

    fn previous_search_result(&mut self) {
        if self.search.len() != 0 {
            self.search.current = self
                .search
                .current
                .checked_sub(1)
                .unwrap_or(self.search.len() - 1);
        }
    }

    fn scroll_offset_for_block(&self, block_index: usize, window_width: f32) -> Result<f32> {
        let Some(document) = self.documents.get(self.active) else {
            return Ok(0.0);
        };
        let width = self.column(window_width).1;
        self.measure_until(width, block_index, f32::INFINITY)?;
        let cache = document.positions.borrow();
        let offset = block_index
            .checked_sub(1)
            .and_then(|i| cache.ends.get(i))
            .copied()
            .unwrap_or(0.);
        let top = document.blocks.get(block_index).map_or(0., |b| {
            reading::gaps(
                b,
                block_index
                    .checked_sub(1)
                    .and_then(|i| document.blocks.get(i)),
                self.zoom,
                self.settings.typography.paragraph,
            )
            .0
        });
        Ok(offset + top)
    }

    fn image_height(&self, source: &str) -> f32 {
        let remote = source.starts_with("https://") || source.starts_with("http://");
        if remote && !self.remote_images.contains_key(source) {
            52. * self.zoom
        } else {
            320. * self.zoom
        }
    }

    fn jump_to_toc_row(&mut self, row: usize, window_width: f32) {
        let Some(block_index) = self
            .documents
            .get(self.active)
            .and_then(|document| document.toc.get(row))
            .map(|entry| entry.block_index)
        else {
            return;
        };
        self.documents[self.active].before_jump();
        if let Ok(offset) = self.scroll_offset_for_block(block_index, window_width)
            && let Some(document) = self.documents.get_mut(self.active)
        {
            document.pending_end = false;
            document.scroll = offset;
        }
    }

    fn sync_toc_active_to_scroll(&mut self, window_width: f32) {
        if self.editing || self.search.open {
            return;
        }
        let Some(document) = self.documents.get(self.active) else {
            self.toc_active_row = None;
            return;
        };
        if document.toc.is_empty() {
            self.toc_active_row = None;
            return;
        }
        let scroll = document.scroll + 24.;
        let old_row = self.toc_active_row;
        if self
            .measure_until(self.column(window_width).1, document.blocks.len(), scroll)
            .is_err()
        {
            return;
        }
        let cache = document.positions.borrow();
        let current = cache.ends.partition_point(|end| *end <= scroll);
        self.toc_active_row = Some(
            document
                .toc
                .visible
                .partition_point(|&i| document.toc.all[i].block_index <= current)
                .saturating_sub(1),
        );
        drop(cache);
        if old_row != self.toc_active_row
            && let Some(row) = self.toc_active_row
        {
            let mut client = RECT::default();
            if unsafe { GetClientRect(self.hwnd, &mut client) }.is_ok()
                && let Some(g) = self.toc_geometry(window_width, client.bottom as f32)
            {
                self.toc_scroll = self
                    .toc_scroll
                    .min(row)
                    .max((row + 1).saturating_sub(g.visible_rows))
                    .min(g.max_offset);
            }
        }
    }

    fn jump_to_search_result(&mut self, window_width: f32) {
        if self.search.open {
            self.reveal_side(self.search.current);
        }
        if self.editing {
            if let Some(range) = self.search.editor_matches.get(self.search.current) {
                unsafe { editor::select(self.edit_control, *range) };
            }
            return;
        }
        let Some(&search::Hit {
            block: block_index,
            start,
            ..
        }) = self.search.matches.get(self.search.current)
        else {
            return;
        };
        self.documents[self.active].before_jump();
        let Ok(mut offset) = self.scroll_offset_for_block(block_index, window_width) else {
            return;
        };
        let Some(doc) = self.documents.get(self.active) else {
            return;
        };
        let Some(b) = doc.blocks.get(block_index) else {
            return;
        };
        let width = self.column(window_width).1;
        let mut code_x = None;
        if matches!(b.kind, BlockKind::TableRow(_)) {
            let first = doc.blocks[..=block_index]
                .iter()
                .rposition(|row| matches!(row.kind, BlockKind::TableRow(true)))
                .unwrap_or(block_index);
            let widths = reading::table_widths(&doc.blocks[first..], width, self.zoom);
            if let Ok((cells, _)) = self.row_layout(b, &widths) {
                for cell in cells {
                    if start >= cell.offset
                        && start < cell.offset + cell.value.encode_utf16().count() as u32
                        && let Some(rect) =
                            text_range_rects(&cell.layout, start - cell.offset, 1, 0., 0.).first()
                    {
                        offset += rect.top + cell.top;
                        break;
                    }
                }
            }
        } else if !matches!(
            b.kind,
            BlockKind::Image(_) | BlockKind::Math | BlockKind::Rule
        ) && let Ok(p) = self.paragraph(b, width)
            && let Some(rect) = text_range_rects(&p.layout, start, 1, 0., 0.).first()
        {
            offset += rect.top;
            if matches!(b.kind, BlockKind::Code(_)) && !self.settings.code_wrap {
                code_x = Some((rect.left - width * 0.35).max(0.));
            }
        }
        let doc = &mut self.documents[self.active];
        doc.pending_end = false;
        doc.scroll = offset;
        if let Some(x) = code_x {
            doc.code_scroll.insert(block_index, x);
        }
    }

    fn toc_geometry(&self, width: f32, height: f32) -> Option<TocGeometry> {
        let document = self.documents.get(self.active)?;
        if (!self.editing && !self.search.open && document.toc.is_empty())
            || width < 80.
            || height < TOP_BAR + 100.
        {
            return None;
        }
        let panel = air::rect(
            rail::W,
            TOP_BAR,
            air::sidebar_width(width),
            height - TOP_BAR,
        );
        let rows_top = panel.top
            + if self.search.open {
                if self.desk.replacing { 226. } else { 136. }
            } else {
                64.
            };
        let foot = if self.search.open {
            12.
        } else if self.editing {
            53.
        } else {
            TOC_FOOT
        };
        let visible_rows = ((panel.bottom - rows_top - foot) / TOC_ROW).floor().max(1.) as usize;
        let max_offset = self.side_len().saturating_sub(visible_rows);
        let (track, thumb) = if max_offset > 0 {
            let track = D2D_RECT_F {
                left: panel.right - 9.0,
                top: rows_top,
                right: panel.right - 4.0,
                bottom: panel.bottom - foot,
            };
            let track_height = (track.bottom - track.top).max(1.0);
            let thumb_height = (visible_rows as f32 / self.side_len() as f32 * track_height)
                .max(34.0)
                .min(track_height);
            let travel = (track_height - thumb_height).max(0.0);
            let fraction = self.side_scroll().min(max_offset) as f32 / max_offset as f32;
            let thumb_top = track.top + fraction * travel;
            (
                Some(track),
                Some(D2D_RECT_F {
                    left: track.left,
                    top: thumb_top,
                    right: track.right,
                    bottom: thumb_top + thumb_height,
                }),
            )
        } else {
            (None, None)
        };
        Some(TocGeometry {
            panel,
            rows_top,
            visible_rows,
            max_offset,
            track,
            thumb,
        })
    }

    fn control_at(&self, x: f32, y: f32, width: f32, height: f32) -> Option<ControlId> {
        if let Some(p) = &self.desk.popup {
            return p.at(x, y, width, height);
        }
        if self.preview_image.is_some() || self.remote_prompt.is_some() {
            return self
                .hit_regions
                .iter()
                .enumerate()
                .rev()
                .find(|(_, region)| region.contains(x, y))
                .map(|(index, _)| ControlId::DynamicHit(index));
        }
        if self.settings_open {
            if !self.settings_target_open {
                return None;
            }
            let panel = settings_panel_rect(width, height);
            if self.desk.fonts.is_open() {
                return self.desk.fonts.hit(panel, x, y);
            }
            return typography::hit(panel, x, y, self.settings_page);
        }
        if !self.desk.focus && point_in_rect(x, y, workspace::logo(width)) {
            return Some(ControlId::Logo);
        }
        if !self.desk.focus
            && let Some(id) = rail::hit(x, y, height)
        {
            if (id == ControlId::TocLauncher && !self.has_outline())
                || (self.documents.is_empty()
                    && matches!(id, ControlId::ToolEdit | ControlId::ToolSearch))
            {
                return None;
            }
            return Some(id);
        }
        if self.documents.is_empty() && point_in_rect(x, y, empty_open_button_rect(width, height)) {
            return Some(ControlId::EmptyOpen);
        }
        if self.search.open {
            let panel = search_panel_rect(width, TOP_BAR);
            if self.editing {
                if point_in_rect(x, y, replace::toggle(panel)) {
                    return Some(ControlId::ToggleReplace);
                }
                if self.desk.replacing {
                    for all in [false, true] {
                        if point_in_rect(x, y, replace::action(panel, all)) {
                            return Some(ControlId::Replace(all));
                        }
                    }
                }
            }
            for next in [false, true] {
                if point_in_rect(x, y, chrome::step_rect(panel, next)) {
                    return Some(ControlId::FindStep(next));
                }
            }
            if point_in_rect(
                x,
                y,
                air::close_rect(self.toc_geometry(width, height)?.panel),
            ) {
                return Some(ControlId::SearchClose);
            }
        }
        let external_changed = self
            .documents
            .get(self.active)
            .is_some_and(|document| document.external_changed);
        if external_changed && (self.top()..self.top() + BANNER_HEIGHT).contains(&y) {
            if x >= width - 108.0 {
                return Some(ControlId::BannerIgnore);
            }
            if x >= width - 212.0 {
                return Some(ControlId::BannerReload);
            }
        }
        if self.search.open || (self.toc_open && self.toc_animation_progress() > 0.08) {
            if let Some(geometry) = self.toc_geometry(width, height) {
                let close = air::close_rect(geometry.panel);
                if point_in_rect(x, y, close) {
                    return Some(ControlId::TocClose);
                }
                if x >= geometry.panel.left
                    && x < geometry.panel.right - 10.0
                    && y >= geometry.rows_top
                    && y < geometry.panel.bottom
                {
                    let visible = ((y - geometry.rows_top) / TOC_ROW).floor() as usize;
                    let toc_len = self.side_len();
                    return toc_row_index(
                        self.side_scroll(),
                        geometry.max_offset,
                        visible,
                        geometry.visible_rows,
                        toc_len,
                    )
                    .map(|i| self.outline_control(i, x));
                }
            }
            if point_in_rect(x, y, self.toc_geometry(width, height)?.panel) {
                return None;
            }
        }
        if y < self.top() {
            let g = self.tab_geometry(width);

            if point_in_rect(x, y, air::plus(g)) {
                return Some(ControlId::NewTab);
            }
            if g.overflow && x >= g.tab_left - 28. && x < g.tab_left {
                return Some(ControlId::TabPrevious);
            }
            if g.overflow && x >= g.tab_right && x < g.tab_right + 28. {
                return Some(ControlId::TabNext);
            }
            if let Some(slot) = g.slot(x) {
                let i = g.start + slot;
                if i == self.active && x >= g.tab_left + g.offset(slot + 1) - 52. {
                    return Some(ControlId::TabClose(i));
                }
                return Some(ControlId::Tab(i));
            }
        }
        if let Some((index, _)) = self
            .hit_regions
            .iter()
            .enumerate()
            .rev()
            .find(|(_, region)| region.contains(x, y))
        {
            return Some(ControlId::DynamicHit(index));
        }
        None
    }

    unsafe fn activate_control(&mut self, control: ControlId, width: f32) {
        unsafe { self.start_activation_feedback(control) };
        match control {
            ControlId::Logo => self.menu(None, 10., 50.),
            ControlId::Theme => self.toggle_theme(),
            ControlId::Source(i) => self.source_jump(i),
            ControlId::Match(i) => {
                self.search.current = i;
                self.jump_to_search_result(width);
                unsafe {
                    let _ = SetFocus(Some(self.search_control));
                }
            }
            ControlId::Popup(i) => self.run_item(i),
            ControlId::Slide(_) | ControlId::FontTrack => {}
            ControlId::FontRow(i) => self.select_font(i),
            ControlId::Type(i) => self.edit_type(i),
            ControlId::Replace(all) => self.replace_match(all),
            ControlId::ToggleReplace => {
                if self.desk.replacing {
                    unsafe { self.open_search() }
                } else if let Err(e) = self.open_replace() {
                    unsafe { self.show_toast(e) }
                }
            }
            ControlId::EmptyOpen => {
                if let Some(path) = unsafe { open_dialog(self.hwnd) } {
                    self.open_document(path);
                }
            }
            ControlId::NewTab | ControlId::ToolEdit => {
                let msg = if control == ControlId::NewTab {
                    WM_NEW_DOCUMENT
                } else {
                    WM_TOGGLE_EDIT_MODE
                };
                let _ = unsafe { PostMessageW(Some(self.hwnd), msg, WPARAM(0), LPARAM(0)) };
            }
            ControlId::ToolSearch => {
                if self.search.open {
                    unsafe { self.close_search() };
                } else {
                    unsafe { self.open_search() };
                }
            }
            ControlId::ToolSettings => unsafe { self.open_settings() },
            ControlId::SearchClose => unsafe { self.close_search() },
            ControlId::SettingsClose => {
                unsafe { self.close_settings() };
                let _ = unsafe { SetFocus(Some(self.hwnd)) };
            }
            ControlId::SettingsTab(page) => {
                if page == self.settings_page {
                    return;
                }
                self.settings_tab_animation = Some(ScalarMotion {
                    from: self
                        .settings_tab_animation
                        .map_or(self.settings_page as f32, |m| m.value(Instant::now())),
                    to: page as f32,
                    started: Instant::now(),
                    duration: if self.animations_enabled {
                        Duration::from_millis(130)
                    } else {
                        Duration::ZERO
                    },
                    ease: MotionEase::OutCubic,
                });
                self.settings_page = page;
                unsafe { self.ensure_ui_motion_timer() }
            }
            ControlId::SettingsRow(row) => {
                self.desk.toggles[row] = !self.desk.toggles[row];
                self.settings_animation = Some((row, Instant::now()));
                unsafe { self.ensure_ui_motion_timer() };
            }
            ControlId::TocLauncher => unsafe {
                self.settings.show_outline = Some(!self.toc_target_open);
                if self.toc_target_open {
                    self.close_toc()
                } else {
                    self.close_search();
                    self.open_toc();
                    if !self.editing {
                        let _ = self.reflow_anchor(self.column(width).1);
                        self.sync_toc_active_to_scroll(width);
                        self.toc_scroll = self.toc_active_row.unwrap_or(0).saturating_sub(3);
                    }
                }
            },
            ControlId::FindStep(next) => {
                if next {
                    self.next_search_result();
                } else {
                    self.previous_search_result();
                }
                self.jump_to_search_result(width);
                unsafe {
                    let _ = SetFocus(Some(self.search_control));
                }
            }
            ControlId::TocClose => unsafe {
                self.settings.show_outline = Some(false);
                self.close_toc()
            },
            ControlId::TocFold(row) => self.fold_outline(row),
            ControlId::TocRow(row) => {
                self.toc_active_row = Some(row);
                self.toc_target_feedback = self
                    .documents
                    .get(self.active)
                    .and_then(|document| document.toc.get(row))
                    .map(|entry| (entry.block_index, Instant::now()));
                self.jump_to_toc_row(row, width);
                unsafe { self.ensure_ui_motion_timer() };
            }
            ControlId::Tab(index) => self.activate_document(index),
            ControlId::TabClose(index) => self.close_document(index),
            ControlId::TabPrevious => {
                let previous = self
                    .active
                    .checked_sub(1)
                    .unwrap_or(self.documents.len().saturating_sub(1));
                self.activate_document(previous);
            }
            ControlId::TabNext => {
                if !self.documents.is_empty() {
                    self.activate_document((self.active + 1) % self.documents.len());
                }
            }
            ControlId::BannerReload => {
                if let Err(error) = self.reload_active_document() {
                    unsafe { self.show_toast(&error) };
                }
            }
            ControlId::BannerIgnore => self.ignore_active_change(),
            ControlId::DynamicHit(index) => {
                if let Some(action) = self
                    .hit_regions
                    .get(index)
                    .map(|region| region.action.clone())
                {
                    match action {
                        HitAction::CopyCode(block_index) => {
                            if let Some(block) = self
                                .documents
                                .get(self.active)
                                .and_then(|d| d.blocks.get(block_index))
                                && clipboard::set_text(self.hwnd, &block.text).is_ok()
                            {
                                self.copied_code = Some((block_index, Instant::now()));
                                unsafe {
                                    SetTimer(
                                        Some(self.hwnd),
                                        COPY_FEEDBACK_TIMER,
                                        COPY_FEEDBACK_INTERVAL_MS,
                                        None,
                                    )
                                };
                            }
                        }
                        HitAction::PreviewImage(path) => self.preview_image = Some(path),
                        HitAction::RequestRemoteImage(url) => self.remote_prompt = Some(url),
                        HitAction::ConfirmRemoteImage(url) => {
                            self.remote_prompt = None;
                            self.queue_remote_image(url);
                        }
                        HitAction::CancelRemoteImage => self.remote_prompt = None,
                        HitAction::CloseImagePreview => self.preview_image = None,
                    }
                }
            }
        }
    }

    fn tab_geometry(&self, width: f32) -> TabGeometry {
        calculate_tab_geometry(self.documents.len(), self.active, width)
    }

    unsafe fn set_zoom(&mut self, zoom: f32) {
        let previous = self.zoom;
        self.zoom = zoom.clamp(0.70, 2.0);
        let ratio = self.zoom / previous.max(0.01);
        for document in &mut self.documents {
            document.content_height *= ratio;
            if document.positions.borrow().ends.is_empty() {
                document.scroll *= ratio;
            }
        }
        if let Ok(formats) = Formats::new(
            &self.dwrite,
            self.zoom,
            self.settings.code_wrap,
            &self.settings.typography,
        ) {
            self.formats = formats;
        }
        if !self.edit_font.is_invalid() {
            unsafe { self.rebuild_edit_font() };
        }
        unsafe { invalidate(self.hwnd) };
    }

    fn persist_settings(&mut self) {
        self.settings.dark = self.dark;
        if self.settings.remember_positions {
            for document in &self.documents {
                document.remember(&mut self.settings);
            }
        }
        self.settings
            .remember_tabs(self.documents.iter().map(|d| d.path.as_path()), self.active);
        if self.settings.save(&self.settings_path).is_err() {
            unsafe { self.show_toast("无法写入设置，请检查程序目录权限") };
        }
    }

    unsafe fn capture_window_placement(&mut self) {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if unsafe { GetWindowPlacement(self.hwnd, &mut placement) }.is_err() {
            return;
        }
        let normal = placement.rcNormalPosition;
        let width = normal.right - normal.left;
        let height = normal.bottom - normal.top;
        if width >= 320 && height >= 240 {
            self.settings.window_x = Some(normal.left);
            self.settings.window_y = Some(normal.top);
            self.settings.window_width = Some(width);
            self.settings.window_height = Some(height);
        }
        self.settings.window_maximized = placement.showCmd == SW_SHOWMAXIMIZED.0 as u32;
    }

    fn scrollbar_metrics(&self, width: f32, height: f32) -> Option<ScrollbarMetrics> {
        if width <= 20.0 || height <= self.top() + 18.0 {
            return None;
        }
        let document = self.documents.get(self.active)?;
        let viewport = (height - self.top()).max(1.0);
        let total = document.content_height.max(viewport);
        let max_scroll = (total - viewport).max(0.0);
        if max_scroll < 1.0 {
            return None;
        }
        let track = D2D_RECT_F {
            left: width - 12.0,
            top: self.top() + 7.0,
            right: width - 4.0,
            bottom: height - 8.0,
        };
        let track_height = (track.bottom - track.top).max(1.0);
        let thumb_height = (viewport / total * track_height)
            .max(44.0_f32.min(track_height))
            .min(track_height);
        let travel = (track_height - thumb_height).max(0.0);
        let fraction = (document.scroll / max_scroll).clamp(0.0, 1.0);
        let thumb_top = track.top + fraction * travel;
        Some(ScrollbarMetrics {
            track,
            thumb: D2D_RECT_F {
                left: width - 12.0,
                top: thumb_top,
                right: width - 4.0,
                bottom: thumb_top + thumb_height,
            },
            max_scroll,
        })
    }

    fn draw_scrollbar(
        &self,
        target: &ID2D1DCRenderTarget,
        track_brush: &ID2D1SolidColorBrush,
        thumb_brush: &ID2D1SolidColorBrush,
        width: f32,
        height: f32,
    ) -> Result<()> {
        if self.editing || self.preview_image.is_some() {
            return Ok(());
        }
        let Some(metrics) = self.scrollbar_metrics(width, height) else {
            return Ok(());
        };
        let hovered = self.mouse_pos.is_some_and(|(x, y)| {
            x >= metrics.track.left - 5.0
                && x <= width
                && y >= metrics.track.top
                && y <= metrics.track.bottom
        });
        let dragging = self.scrollbar_drag_offset.is_some();
        let thumb_rect = D2D_RECT_F {
            left: metrics.thumb.left - if hovered || dragging { 2.0 } else { 0.0 },
            ..metrics.thumb
        };
        let palette = Palette::for_dark(self.dark);
        let active_thumb = if dragging {
            Some(brush(target, palette.accent)?)
        } else if hovered {
            Some(brush(
                target,
                lerp_rgb(palette.muted, palette.accent, 0.35),
            )?)
        } else {
            None
        };
        unsafe {
            target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: metrics.track,
                    radiusX: 4.0,
                    radiusY: 4.0,
                },
                track_brush,
            );
            target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: thumb_rect,
                    radiusX: 3.0,
                    radiusY: 3.0,
                },
                active_thumb.as_ref().unwrap_or(thumb_brush),
            );
        }
        Ok(())
    }

    unsafe fn paint(&mut self, hdc: HDC) -> Result<()> {
        let mut rect = RECT::default();
        unsafe { GetClientRect(self.hwnd, &mut rect)? };
        // A minimized window has a zero-sized client area. Binding that rectangle
        // to a Direct2D DC render target can stall inside the graphics driver.
        if rect.right <= rect.left || rect.bottom <= rect.top {
            return Ok(());
        }
        let width = (rect.right - rect.left).max(1) as f32;
        let height = (rect.bottom - rect.top).max(1) as f32;
        if !self.toc_open
            && !self.editing
            && !self.desk.focus
            && !self.search.open
            && !self.settings_open
            && self.has_outline()
            && !self.settings_target_open
            && self.settings.show_outline.unwrap_or(width >= 1000.)
        {
            self.toc_open = true;
            self.toc_target_open = true;
            self.reflow_anchor(self.column(width).1)?;
            self.sync_toc_active_to_scroll(width);
            self.toc_scroll = self.toc_active_row.unwrap_or_default().saturating_sub(3);
        }
        if !self.editing {
            self.restore_anchor(width)?;
        }
        let target = unsafe { self.ensure_target(hdc, &rect)? }.clone();
        let perf_target = self.started.elapsed().as_millis();

        let palette = Palette::for_dark(self.dark);
        let paper = brush(&target, palette.paper)?;
        let top = brush(&target, palette.top)?;
        let text = brush(&target, palette.text)?;
        let muted = brush(&target, palette.muted)?;
        let border = brush(&target, palette.border)?;
        let accent = brush(&target, palette.accent)?;
        let code_bg = brush(&target, palette.code)?;

        let search_hit = brush(&target, palette.search_hit)?;
        let selection_fill = brush(&target, if self.dark { 0x315F82 } else { 0x91BFE9 })?;
        let banner = brush(&target, palette.banner)?;
        let frame = brush(&target, palette.frame)?;
        let caption_hover = brush(&target, palette.caption_hover)?;
        let danger = brush(&target, 0xC42B1C)?;

        let white = brush(&target, 0xFFFFFF)?;
        let perf_brushes = self.started.elapsed().as_millis();
        let mut hit_regions = Vec::new();
        let mut code_boxes = Vec::new();
        let mut text_regions = Vec::new();

        unsafe {
            target.BeginDraw();
            target.Clear(Some(&color(palette.background)));
            target.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: width,
                    bottom: self.top(),
                },
                &top,
            );
            target.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: self.top() - 1.0,
                    right: width,
                    bottom: self.top(),
                },
                &border,
            );
        }

        if !self.desk.focus {
            self.draw_air_tabs(&target, width)?;
            if let Some((from, _, Some(to))) = self.desk.drag {
                let g = self.tab_geometry(width);
                let slot = to.saturating_sub(g.start).min(g.visible.saturating_sub(1));
                let x = if to > from {
                    g.tab_left + g.offset(slot + 1) - 6.
                } else {
                    g.tab_left + g.offset(slot) - 5.
                };
                air::fill(&target, &accent, air::rect(x, 10., 3., 32.), 1.5);
            }
            let top_ink = brush(&target, if self.dark { 0xB5C2D2 } else { 0x606672 })?;

            self.draw_window_buttons(&target, &top_ink, &caption_hover, &danger, &white, width)?;
        }

        if self.documents.is_empty() {
            let button_rect = empty_open_button_rect(width, height);
            let control = ControlId::EmptyOpen;
            let hover = self.control_hover_amount(control);
            let pressed = self.interaction.pressed == Some(control);
            unsafe {
                target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: button_rect,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    },
                    &accent,
                );
            }
            if hover > 0.0 || pressed {
                let feedback = brush_with_alpha(
                    &target,
                    if pressed { 0x000000 } else { 0xFFFFFF },
                    if pressed { 0.12 } else { hover * 0.10 },
                )?;
                unsafe {
                    target.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: button_rect,
                            radiusX: 8.0,
                            radiusY: 8.0,
                        },
                        &feedback,
                    );
                }
            }
            draw_text_centered(
                &self.dwrite,
                &target,
                &self.formats.ui,
                &white,
                "打开文件",
                D2D_RECT_F {
                    top: button_rect.top + if pressed { 1.0 } else { 0.0 },
                    bottom: button_rect.bottom + if pressed { 1.0 } else { 0.0 },
                    ..button_rect
                },
            )?;
            draw_text_centered(
                &self.dwrite,
                &target,
                &self.formats.ui,
                &muted,
                "Ctrl+O",
                D2D_RECT_F {
                    left: button_rect.left,
                    top: button_rect.bottom + 10.0,
                    right: button_rect.right,
                    bottom: button_rect.bottom + 34.0,
                },
            )?;
        } else {
            unsafe {
                target.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: self.top(),
                        right: width,
                        bottom: height,
                    },
                    &paper,
                );
            }
            if !self.editing {
                self.reflow_anchor(self.column(width).1)?;
                if self.documents[self.active].pending_end
                    && !self.documents[self.active].load.pending()
                {
                    let doc = &self.documents[self.active];
                    let end = self.scroll_offset_for_block(doc.blocks.len(), width)?;
                    self.documents[self.active].scroll = end + self.top() + 97. + BANNER_HEIGHT;
                    self.documents[self.active].pending_end = false;
                }
                let clip_top = self.top()
                    + if self.documents[self.active].external_changed {
                        BANNER_HEIGHT
                    } else {
                        0.0
                    };
                unsafe {
                    target.PushAxisAlignedClip(
                        &D2D_RECT_F {
                            left: self.column(width).0 - 12.,
                            top: clip_top,
                            right: (self.column(width).0 + self.column(width).1 + 12.)
                                .min(width - 14.),
                            bottom: height,
                        },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    )
                };
                let content_height = self.draw_document(
                    &target,
                    &text,
                    &muted,
                    &border,
                    &accent,
                    &code_bg,
                    &search_hit,
                    &selection_fill,
                    width,
                    height,
                    &mut hit_regions,
                    &mut code_boxes,
                    &mut text_regions,
                )?;
                unsafe { target.PopAxisAlignedClip() };
                let viewport = (height - self.top()).max(1.);
                if let Some(document) = self.documents.get_mut(self.active) {
                    document.content_height = content_height;

                    let max_scroll = (content_height - viewport).max(0.0);
                    document.scroll = document.scroll.min(max_scroll);
                    document.positions.borrow_mut().last_max = max_scroll;
                    document.preview_laid_out();
                }
            }
        }
        if self.settings_open
            && self.editing
            && let Some(bitmap) = &self.desk.edit_backdrop
        {
            let size = unsafe { bitmap.GetSize() };
            let y = TOP_BAR
                + if self
                    .documents
                    .get(self.active)
                    .is_some_and(|d| d.external_changed)
                {
                    BANNER_HEIGHT
                } else {
                    0.
                };
            let dest = air::rect(self.side_width(width), y, size.width, size.height);
            unsafe {
                target.DrawBitmap(
                    bitmap,
                    Some(&dest),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                )
            }
        }
        self.draw_overlays(
            &target,
            &text,
            &muted,
            &border,
            &accent,
            &banner,
            width,
            height,
            &mut hit_regions,
        )?;
        self.draw_scrollbar(
            &target,
            &brush(&target, if self.dark { 0x1C2C3D } else { 0xF5F6F9 })?,
            &brush(&target, if self.dark { 0x59687A } else { 0xD9DBE2 })?,
            width,
            height,
        )?;
        self.draw_menu(&target, width, height)?;
        if self.settings_open {
            self.draw_preferences(
                &target,
                settings_panel_rect(width, height),
                self.settings_surface_progress(),
                width,
                height,
            )?;
        }
        self.hit_regions = hit_regions;
        self.code_boxes = code_boxes;
        self.text_regions = text_regions;
        // A crisp inner frame keeps the portable borderless window legible on
        // white desktops and beside other light applications.
        unsafe {
            target.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: width,
                    bottom: 1.0,
                },
                &frame,
            );
            target.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: height - 1.0,
                    right: width,
                    bottom: height,
                },
                &frame,
            );
            target.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: 1.0,
                    bottom: height,
                },
                &frame,
            );
            target.FillRectangle(
                &D2D_RECT_F {
                    left: width - 1.0,
                    top: 0.0,
                    right: width,
                    bottom: height,
                },
                &frame,
            );
        }
        let perf_layout = self.started.elapsed().as_millis();

        let result = unsafe { target.EndDraw(None, None) };
        if result.is_err() {
            self.target = None;
            self.desk.edit_backdrop = None;
            self.image_cache.borrow_mut().clear();
        }
        result?;

        if self.first_paint.is_none() {
            let elapsed = self.started.elapsed().as_millis();
            self.first_paint = Some(elapsed);
            // Opt-in instrumentation used by the performance harness. Normal
            // launches neither inspect nor create a benchmark file before paint.
            if let Some(path) = std::env::var_os("MARKDOWN_BENCH_OUTPUT") {
                let report = format!(
                    "d2d={}\ndwrite={}\nformats={}\nparse={}\ntarget={}\nbrushes={}\nlayout={}\nfirst={}\n",
                    self.perf_d2d,
                    self.perf_dwrite,
                    self.perf_formats,
                    self.perf_parse,
                    perf_target,
                    perf_brushes,
                    perf_layout,
                    elapsed
                );
                let _ = fs::write(path, report);
            }
            // Local images are deliberately decoded after the window has become
            // visible, so a tiny README cannot be held hostage by a large image.
            unsafe { invalidate(self.hwnd) };
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_window_buttons(
        &self,
        target: &ID2D1DCRenderTarget,
        muted: &ID2D1SolidColorBrush,
        hover: &ID2D1SolidColorBrush,
        danger: &ID2D1SolidColorBrush,
        white: &ID2D1SolidColorBrush,
        width: f32,
    ) -> Result<()> {
        let start = width - WINDOW_BUTTON * 3.0;
        let edge = brush(target, Palette::for_dark(self.dark).border)?;
        air::fill(target, &edge, air::rect(start - 5., 19., 1., 16.), 0.);
        for (index, button) in [
            CaptionButton::Minimize,
            CaptionButton::Maximize,
            CaptionButton::Close,
        ]
        .into_iter()
        .enumerate()
        {
            let x = start + (index as f32 + 0.5) * WINDOW_BUTTON;
            let active = self.caption_hover == Some(button) || self.caption_pressed == Some(button);
            let close = button == CaptionButton::Close;
            if active {
                air::fill(
                    target,
                    if close { danger } else { hover },
                    air::rect(x - 16., 11., 32., 32.),
                    5.,
                );
            }
            let b = if close && active { white } else { muted };
            let stroke =
                |a, b1: f32, c, d: f32| air::line(target, b, x + a, 27. + b1, x + c, 27. + d, 1.9);
            let square = |left, top: f32, size| unsafe {
                target.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: air::rect(x + left, 27. + top, size, size),
                        radiusX: 2.2,
                        radiusY: 2.2,
                    },
                    b,
                    1.85,
                    None,
                )
            };
            match button {
                CaptionButton::Minimize => stroke(-8., 0., 8., 0.),
                CaptionButton::Close => {
                    stroke(-7., -7., 7., 7.);
                    stroke(-7., 7., 7., -7.);
                }
                CaptionButton::Maximize if unsafe { IsZoomed(self.hwnd).as_bool() } => {
                    square(-7., -4., 11.);
                    stroke(-4., -7., 5., -7.);
                    stroke(5., -7., 7., -5.);
                    stroke(7., -5., 7., 4.);
                }
                CaptionButton::Maximize => square(-7., -7., 14.),
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_overlays(
        &self,
        target: &ID2D1DCRenderTarget,
        text: &ID2D1SolidColorBrush,
        muted: &ID2D1SolidColorBrush,
        border: &ID2D1SolidColorBrush,
        accent: &ID2D1SolidColorBrush,
        panel: &ID2D1SolidColorBrush,
        width: f32,
        height: f32,
        hit_regions: &mut Vec<HitRegion>,
    ) -> Result<()> {
        let external_changed = self
            .documents
            .get(self.active)
            .is_some_and(|document| document.external_changed);

        if external_changed {
            unsafe {
                target.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: self.top(),
                        right: width,
                        bottom: self.top() + BANNER_HEIGHT,
                    },
                    panel,
                );
                target.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: self.top() + BANNER_HEIGHT - 1.0,
                        right: width,
                        bottom: self.top() + BANNER_HEIGHT,
                    },
                    border,
                );
            }
            draw_text(
                &self.dwrite,
                target,
                &self.formats.ui,
                text,
                if self.documents[self.active].load == Load::Failed {
                    "全文加载失败，仅显示部分内容"
                } else {
                    "磁盘文件已更改或删除"
                },
                self.side_width(width) + 12.,
                self.top() + 11.0,
                (width - self.side_width(width) - 234.).max(1.),
            )?;
            draw_text(
                &self.dwrite,
                target,
                &self.formats.ui,
                accent,
                "重新加载",
                width - 190.0,
                self.top() + 11.0,
                78.0,
            )?;
            draw_text(
                &self.dwrite,
                target,
                &self.formats.ui,
                muted,
                "忽略",
                width - 88.0,
                self.top() + 11.0,
                60.0,
            )?;
        }

        self.draw_strip(target, height)?;
        if (self.search.open || self.toc_open)
            && let Some(g) = self.toc_geometry(width, height)
        {
            if self.search.open || self.editing {
                self.draw_side_list(target, g)?;
            } else {
                self.draw_air_outline(target, g)?;
            }
        }
        if !self.settings_open
            && let Some((message, created)) = self.toast.as_ref()
            && created.elapsed().as_millis() < 1460
        {
            let elapsed = created.elapsed().as_secs_f32() * 1000.0;
            let opacity = if elapsed < 140.0 {
                1.0 - (1.0 - elapsed / 140.0).powi(3)
            } else if elapsed > 1340.0 {
                ((1460.0 - elapsed) / 120.0).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let offset = 4.0 * (1.0 - (elapsed / 140.0).clamp(0.0, 1.0));
            let palette = Palette::for_dark(self.dark);
            let toast_panel = brush_with_alpha(target, palette.banner, opacity)?;
            let toast_border = brush_with_alpha(target, palette.border, opacity)?;
            let toast_text = brush_with_alpha(target, palette.text, opacity)?;
            let toast_width = 150.0;
            let toast_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: (width - toast_width) * 0.5,
                    top: self.top() + 16.0 + offset,
                    right: (width + toast_width) * 0.5,
                    bottom: self.top() + 56.0 + offset,
                },
                radiusX: 8.0,
                radiusY: 8.0,
            };
            unsafe {
                target.FillRoundedRectangle(&toast_rect, &toast_panel);
                target.DrawRoundedRectangle(&toast_rect, &toast_border, 1.0, None);
            }
            draw_text(
                &self.dwrite,
                target,
                &self.formats.ui,
                &toast_text,
                message,
                toast_rect.rect.left + 24.0,
                toast_rect.rect.top + 10.0,
                toast_width - 36.0,
            )?;
        }
        if let Some(url) = self.remote_prompt.as_ref() {
            let prompt_width = 620.0_f32.min(width - 32.0).max(300.0);
            let left = (width - prompt_width) * 0.5;
            let top = (height - 204.0) * 0.5;
            let prompt = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left,
                    top,
                    right: left + prompt_width,
                    bottom: top + 204.0,
                },
                radiusX: 12.0,
                radiusY: 12.0,
            };
            unsafe {
                target.FillRoundedRectangle(&prompt, panel);
                target.DrawRoundedRectangle(&prompt, border, 1.0, None);
            }
            draw_text(
                &self.dwrite,
                target,
                &self.formats.title,
                text,
                "是否加载远程图片？",
                left + 26.0,
                top + 22.0,
                prompt_width - 52.0,
            )?;
            draw_text(
                &self.dwrite,
                target,
                &self.formats.ui,
                muted,
                "仅加载这一次，不会执行网页内容。图片上限 25MB。",
                left + 26.0,
                top + 60.0,
                prompt_width - 52.0,
            )?;
            draw_text(
                &self.dwrite,
                target,
                &self.formats.ui,
                text,
                url,
                left + 26.0,
                top + 92.0,
                prompt_width - 52.0,
            )?;
            let confirm_rect = D2D_RECT_F {
                left: left + prompt_width - 196.0,
                top: top + 148.0,
                right: left + prompt_width - 100.0,
                bottom: top + 184.0,
            };
            let cancel_rect = D2D_RECT_F {
                left: left + prompt_width - 92.0,
                top: top + 148.0,
                right: left + prompt_width - 20.0,
                bottom: top + 184.0,
            };
            unsafe {
                target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: confirm_rect,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    accent,
                );
                target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: cancel_rect,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    border,
                );
            }
            draw_text(
                &self.dwrite,
                target,
                &self.formats.ui,
                text,
                "加载一次",
                confirm_rect.left + 20.0,
                confirm_rect.top + 8.0,
                70.0,
            )?;
            draw_text(
                &self.dwrite,
                target,
                &self.formats.ui,
                text,
                "取消",
                cancel_rect.left + 20.0,
                cancel_rect.top + 8.0,
                46.0,
            )?;
            hit_regions.push(HitRegion {
                rect: confirm_rect,
                action: HitAction::ConfirmRemoteImage(url.clone()),
            });
            hit_regions.push(HitRegion {
                rect: cancel_rect,
                action: HitAction::CancelRemoteImage,
            });
        }
        if let Some(path) = self.preview_image.as_deref()
            && let Some(asset) = self.load_image(target, path)
        {
            let overlay = D2D_RECT_F {
                left: 0.0,
                top: self.top(),
                right: width,
                bottom: height,
            };
            unsafe { target.FillRectangle(&overlay, panel) };
            let max_width = (width - 80.0).max(100.0);
            let max_height = (height - self.top() - 90.0).max(100.0);
            let scale = (max_width / asset.width)
                .min(max_height / asset.height)
                .min(1.0);
            let draw_width = asset.width * scale;
            let draw_height = asset.height * scale;
            let destination = D2D_RECT_F {
                left: (width - draw_width) * 0.5,
                top: self.top() + (height - self.top() - draw_height) * 0.5,
                right: (width + draw_width) * 0.5,
                bottom: self.top() + (height - self.top() + draw_height) * 0.5,
            };
            unsafe {
                target.DrawBitmap(
                    &asset.bitmap,
                    Some(&destination),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                )
            };
            draw_text(
                &self.dwrite,
                target,
                &self.formats.ui,
                muted,
                "点击任意处或按 Esc 关闭预览",
                28.0,
                height - 34.0,
                width - 56.0,
            )?;
            hit_regions.push(HitRegion {
                rect: overlay,
                action: HitAction::CloseImagePreview,
            });
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_document(
        &self,
        target: &ID2D1DCRenderTarget,
        text: &ID2D1SolidColorBrush,
        muted: &ID2D1SolidColorBrush,
        border: &ID2D1SolidColorBrush,
        accent: &ID2D1SolidColorBrush,
        code_bg: &ID2D1SolidColorBrush,
        search_hit: &ID2D1SolidColorBrush,
        selection_fill: &ID2D1SolidColorBrush,
        width: f32,
        height: f32,
        hit_regions: &mut Vec<HitRegion>,
        code_boxes: &mut Vec<CodeBox>,
        text_regions: &mut Vec<TextHitRegion>,
    ) -> Result<f32> {
        let document = &self.documents[self.active];
        let palette = Palette::for_dark(self.dark);
        let search_term =
            brush_with_alpha(target, palette.accent, if self.dark { 0.28 } else { 0.22 })?;
        let search_term_current = brush(target, if self.dark { 0x895E24 } else { 0xFFD47B })?;
        let (left, content_width) = self.column(width);
        let mut widths = Vec::new();
        let mark = brush(target, if self.dark { 0x615327 } else { 0xFFF0AE })?;
        let quote_line = brush(target, Palette::for_dark(self.dark).accent)?;
        let table_line = brush(target, if self.dark { 0x374555 } else { 0xD7DCE6 })?;
        let header = if document.external_changed {
            BANNER_HEIGHT
        } else {
            0.
        };
        let padding = 49.;
        self.measure_until(
            content_width,
            document.blocks.len(),
            document.scroll + height + 350.,
        )?;
        let cache = document.positions.borrow();
        let layout_complete = cache.ends.len() == document.blocks.len();
        let measured = cache.ends.last().copied().unwrap_or(0.) + header + padding + 48.;
        let total = if layout_complete {
            measured.max(height - self.top())
        } else {
            document.content_height.max(measured)
        };
        let scroll = document.scroll.min((total - height + self.top()).max(0.));
        let first = cache.ends.partition_point(|end| *end < scroll - padding);
        let mut y = self.top() + padding + header - scroll
            + first.checked_sub(1).map_or(0., |i| cache.ends[i]);
        let selection = self.selection_range();
        for (block_index, block) in document.blocks.iter().enumerate().skip(first) {
            let active_match = self
                .search
                .matches
                .get(self.search.current)
                .filter(|hit| hit.block == block_index)
                .map(|hit| hit.start);
            let global_block_start = document
                .plain_offsets
                .get(block_index)
                .copied()
                .unwrap_or_default();
            if y >= height {
                break;
            }
            let (top_gap, bottom_gap) = reading::gaps(
                block,
                block_index.checked_sub(1).map(|i| &document.blocks[i]),
                self.zoom,
                self.settings.typography.paragraph,
            );
            let brush_ref = if block.alignment == CellAlignment::Center
                && matches!(block.kind, BlockKind::Paragraph)
            {
                muted
            } else {
                text
            };
            y += top_gap;
            if matches!(block.kind, BlockKind::Rule) {
                if y > self.top() && y < height {
                    unsafe {
                        target.FillRectangle(
                            &D2D_RECT_F {
                                left,
                                top: y,
                                right: left + content_width,
                                bottom: y + 1.0,
                            },
                            border,
                        )
                    };
                }
                y += 1. + bottom_gap;
                continue;
            }
            if let BlockKind::Image(source) = &block.kind {
                let reserved_height = self.image_height(source);
                let image_box = D2D_RECT_F {
                    left,
                    top: y,
                    right: left + content_width,
                    bottom: y + reserved_height,
                };
                let remote = source.starts_with("https://") || source.starts_with("http://");
                let local_path = if remote {
                    self.remote_images.get(source).cloned()
                } else {
                    crate::links::local_image(&document.path, source)
                };
                let defer_local_image = !remote && self.first_paint.is_none();
                let asset = if defer_local_image || y + reserved_height < self.top() || y > height {
                    None
                } else {
                    local_path
                        .as_deref()
                        .and_then(|path| self.load_image(target, path))
                };
                if y + reserved_height > self.top() && y < height {
                    if let Some(asset) = asset {
                        let scale = (content_width / asset.width)
                            .min(reserved_height / asset.height)
                            .min(1.0);
                        let draw_width = asset.width * scale;
                        let draw_height = asset.height * scale;
                        let destination = D2D_RECT_F {
                            left: left + (content_width - draw_width) * 0.5,
                            top: y + (reserved_height - draw_height) * 0.5,
                            right: left + (content_width + draw_width) * 0.5,
                            bottom: y + (reserved_height + draw_height) * 0.5,
                        };
                        unsafe {
                            target.DrawBitmap(
                                &asset.bitmap,
                                Some(&destination),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            )
                        };
                        if let Some(path) = local_path {
                            hit_regions.push(HitRegion {
                                rect: destination,
                                action: HitAction::PreviewImage(path),
                            });
                        }
                    } else {
                        let placeholder = D2D1_ROUNDED_RECT {
                            rect: image_box,
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        unsafe {
                            target.FillRoundedRectangle(&placeholder, code_bg);
                            target.DrawRoundedRectangle(&placeholder, border, 1.0, None);
                        }
                        let label = if remote {
                            if self.remote_pending.contains(source) {
                                "正在后台加载远程图片…"
                            } else if self.remote_images.contains_key(source) {
                                "远程图片格式不受支持"
                            } else {
                                "远程图片已拦截 · 点击确认加载"
                            }
                        } else if defer_local_image {
                            "正在加载本地图片…"
                        } else {
                            "本地图片不存在或格式不受支持"
                        };
                        draw_text(
                            &self.dwrite,
                            target,
                            &self.formats.body,
                            muted,
                            label,
                            left + 28.0,
                            y + (reserved_height - 27. * self.zoom) * 0.5,
                            content_width - 56.0,
                        )?;
                        if remote
                            && !self.remote_images.contains_key(source)
                            && !self.remote_pending.contains(source)
                        {
                            hit_regions.push(HitRegion {
                                rect: image_box,
                                action: HitAction::RequestRemoteImage(source.clone()),
                            });
                        }
                    }
                }
                y += reserved_height + bottom_gap;
                continue;
            }

            if let BlockKind::TableRow(header) = block.kind {
                if header || widths.is_empty() {
                    let start = if header {
                        block_index
                    } else {
                        document.blocks[..block_index]
                            .iter()
                            .rposition(|b| matches!(b.kind, BlockKind::TableRow(true)))
                            .unwrap_or(block_index)
                    };
                    widths =
                        reading::table_widths(&document.blocks[start..], content_width, self.zoom);
                }
                let (cells, row_height) = self.row_layout(block, &widths)?;
                if y + row_height > self.top() && y < height {
                    let row = D2D_RECT_F {
                        left,
                        top: y,
                        right: left + content_width,
                        bottom: y + row_height,
                    };
                    unsafe {
                        target.FillRectangle(
                            &D2D_RECT_F {
                                top: row.bottom - 1.,
                                ..row
                            },
                            &table_line,
                        );
                    }
                    for cell in cells {
                        let x = left + cell.x;
                        let cy = y + cell.top;
                        let len = cell.value.encode_utf16().count() as u32;
                        draw_spans(
                            target,
                            &cell.layout,
                            block,
                            cell.offset,
                            len,
                            x,
                            cy,
                            code_bg,
                            &mark,
                            accent,
                        )?;
                        if self.search.open {
                            draw_search_term_highlights(
                                target,
                                &search_term,
                                &search_term_current,
                                active_match,
                                &cell.layout,
                                search::in_span(
                                    &self.search.matches,
                                    block_index,
                                    cell.offset,
                                    len,
                                ),
                                x,
                                cy,
                                cell.offset,
                            );
                        }
                        draw_selection_highlight(
                            target,
                            selection_fill,
                            &cell.layout,
                            x,
                            cy,
                            global_block_start + cell.offset,
                            len,
                            selection,
                        );
                        unsafe {
                            target.DrawTextLayout(
                                Vector2 { X: x, Y: cy },
                                &cell.layout,
                                if header { muted } else { text },
                                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                            );
                        }
                        text_regions.push(TextHitRegion {
                            link_origin: (!block.links.is_empty())
                                .then_some((block_index, cell.offset)),
                            rect: D2D_RECT_F {
                                left: x,
                                top: cy,
                                right: x + cell.width,
                                bottom: cy + cell.height,
                            },
                            layout: cell.layout,
                            origin_x: x,
                            origin_y: cy,
                            global_start_utf16: global_block_start + cell.offset,
                            length_utf16: len,
                        });
                    }
                }
                y += row_height + bottom_gap;
                continue;
            }
            if matches!(block.kind, BlockKind::Math) {
                let source = block.math_source.as_deref().unwrap_or(&block.text);
                let (formula, font_size, block_height) = self.formula_box(source, content_width)?;
                if y + block_height > self.top() && y < height {
                    if let Some(formula) = formula {
                        let fitted = formula.measure(font_size);
                        formula.draw(
                            &self.d2d,
                            target,
                            &mut self.math_geometry.borrow_mut(),
                            left + (content_width - fitted.0) * 0.5,
                            y + 14.0 * self.zoom,
                            font_size,
                        )?;
                    } else {
                        draw_text(
                            &self.dwrite,
                            target,
                            &self.formats.math,
                            text,
                            source,
                            left,
                            y + 14.0 * self.zoom,
                            content_width,
                        )?;
                    }
                }
                y += block_height + bottom_gap;
                continue;
            }
            let reading::Paragraph {
                layout,
                inset,
                height: layout_height,
                marker,
            } = self.paragraph(block, content_width)?;
            let display = &block.text;
            let len = display.encode_utf16().count() as u32;
            let code = matches!(block.kind, BlockKind::Code(_));
            let total = layout_height + if code { 56. } else { 0. };
            if y + total <= self.top() || y >= height {
                y += total + bottom_gap;
                continue;
            }
            let mut global_block_start = global_block_start;
            if let Some((marker, dx, units)) = marker {
                let x = left + dx;
                let height = 27. * self.zoom;
                draw_selection_highlight(
                    target,
                    selection_fill,
                    &marker,
                    x,
                    y,
                    global_block_start,
                    units - 2,
                    selection,
                );
                let ink = if block.list_marker.as_deref() == Some("☑") {
                    accent
                } else {
                    muted
                };
                unsafe {
                    target.DrawTextLayout(
                        Vector2 { X: x, Y: y },
                        &marker,
                        ink,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
                text_regions.push(TextHitRegion {
                    link_origin: None,
                    rect: D2D_RECT_F {
                        left: x,
                        top: y,
                        right: left + inset - 8.,
                        bottom: y + height,
                    },
                    layout: marker,
                    origin_x: x,
                    origin_y: y,
                    global_start_utf16: global_block_start,
                    length_utf16: units - 2,
                });
                global_block_start += units;
            }
            if let Some((target_block, started)) = self.toc_target_feedback
                && target_block == block_index
                && y + layout_height > self.top()
                && y < height
            {
                let t = (started.elapsed().as_secs_f32() / 0.65).clamp(0.0, 1.0);
                let highlight = brush_with_alpha(
                    target,
                    Palette::for_dark(self.dark).accent,
                    0.12 * (1.0 - t).powi(2),
                )?;
                unsafe {
                    target.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: left - 10.0,
                                top: y - 5.0,
                                right: left + content_width + 10.0,
                                bottom: y + layout_height + 5.0,
                            },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        },
                        &highlight,
                    );
                }
            }
            let viewport = (content_width - inset * 2.).max(1.);
            let overflow = if code && !self.settings.code_wrap {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                unsafe {
                    layout.GetMetrics(&mut metrics)?;
                }
                (metrics.widthIncludingTrailingWhitespace - viewport).max(0.)
            } else {
                0.
            };
            let shift = document
                .code_scroll
                .get(&block_index)
                .copied()
                .unwrap_or(0.)
                .min(overflow);
            let text_x = left + inset - shift;
            let text_y = if matches!(block.kind, BlockKind::Code(_)) {
                y + 40.0
            } else {
                y
            };
            if code {
                if matches!(&block.kind, BlockKind::Code(Some(language)) if language.eq_ignore_ascii_case("json"))
                {
                    let syntax_key = brush(target, if self.dark { 0xFF7B72 } else { 0xD73A49 })?;
                    let syntax_string = brush(target, if self.dark { 0x7EE787 } else { 0x22863A })?;
                    let syntax_number = brush(target, if self.dark { 0xFFA657 } else { 0xE36209 })?;
                    apply_json_highlighting(
                        &layout,
                        &block.text,
                        &syntax_key,
                        &syntax_string,
                        &syntax_number,
                    )?;
                }
                let box_height = layout_height + 56.0;
                let code_rect = D2D_RECT_F {
                    left,
                    top: y,
                    right: left + content_width,
                    bottom: y + box_height,
                };
                code_boxes.push(CodeBox {
                    rect: code_rect,
                    index: block_index,
                    limit: overflow,
                });
                if y + box_height > self.top() && y < height {
                    let rounded = D2D1_ROUNDED_RECT {
                        rect: code_rect,
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    unsafe { target.FillRoundedRectangle(&rounded, code_bg) };
                }
                if y + box_height > self.top() && y < height {
                    unsafe {
                        target.PushAxisAlignedClip(
                            &D2D_RECT_F {
                                left: left + inset,
                                top: y + 34.0,
                                right: left + content_width - inset,
                                bottom: y + box_height - 8.0,
                            },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        if self.search.open {
                            draw_search_term_highlights(
                                target,
                                &search_term,
                                &search_term_current,
                                active_match,
                                &layout,
                                search::in_span(&self.search.matches, block_index, 0, len),
                                text_x,
                                text_y,
                                0,
                            );
                        }
                        draw_selection_highlight(
                            target,
                            selection_fill,
                            &layout,
                            text_x,
                            text_y,
                            global_block_start,
                            len,
                            selection,
                        );
                        target.DrawTextLayout(
                            Vector2 {
                                X: text_x,
                                Y: text_y,
                            },
                            &layout,
                            brush_ref,
                            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        );
                        target.PopAxisAlignedClip();
                        if overflow > 0.5 {
                            let span = (viewport * viewport / (viewport + overflow))
                                .max(24.)
                                .min(viewport);
                            let x = left + inset + (viewport - span) * shift / overflow;
                            let y = code_rect.bottom - 8.;
                            target.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: x,
                                        right: x + span,
                                        top: y,
                                        bottom: y + 3.,
                                    },
                                    radiusX: 1.5,
                                    radiusY: 1.5,
                                },
                                &quote_line,
                            );
                        }
                    };
                    text_regions.push(TextHitRegion {
                        link_origin: None,
                        rect: D2D_RECT_F {
                            left: left + inset,
                            top: y + 34.0,
                            right: left + content_width - inset,
                            bottom: y + box_height - 8.0,
                        },
                        layout: layout.clone(),
                        origin_x: text_x,
                        origin_y: text_y,
                        global_start_utf16: global_block_start,
                        length_utf16: len,
                    });
                }
                if y + box_height > self.top() && y < height {
                    if let BlockKind::Code(language) = &block.kind {
                        draw_single_line_ellipsis(
                            &self.dwrite,
                            target,
                            &self.formats.ui,
                            muted,
                            language.as_deref().unwrap_or("text"),
                            code_rect.left + 14.,
                            code_rect.top + 9.,
                            (content_width - 125.).max(25.),
                            22.,
                        )?;
                    }
                    let copied_elapsed = self.copied_code.and_then(|(index, started)| {
                        (index == block_index).then(|| started.elapsed())
                    });
                    let copied =
                        copied_elapsed.is_some_and(|elapsed| elapsed < Duration::from_millis(1500));
                    let copy_width = if copied { 76.0 } else { 62.0 };
                    let copy_rect = D2D_RECT_F {
                        left: code_rect.right - 14.0 - copy_width,
                        top: code_rect.top + 6.0,
                        right: code_rect.right - 14.0,
                        bottom: code_rect.top + 32.0,
                    };
                    let hovered = self.mouse_pos.is_some_and(|(mouse_x, mouse_y)| {
                        mouse_x >= copy_rect.left
                            && mouse_x < copy_rect.right
                            && mouse_y >= copy_rect.top
                            && mouse_y < copy_rect.bottom
                    });
                    if hovered || copied {
                        unsafe {
                            target.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: copy_rect,
                                    radiusX: 5.0,
                                    radiusY: 5.0,
                                },
                                search_hit,
                            );
                        }
                    }
                    if copied {
                        let progress = copied_elapsed
                            .map(|elapsed| (elapsed.as_secs_f32() / 0.18).min(1.0))
                            .unwrap_or(1.0);
                        let origin_x = copy_rect.left + 7.0;
                        let origin_y = copy_rect.top + 13.0;
                        let first = (progress / 0.42).min(1.0);
                        let second = ((progress - 0.42) / 0.58).clamp(0.0, 1.0);
                        unsafe {
                            target.DrawLine(
                                Vector2 {
                                    X: origin_x,
                                    Y: origin_y,
                                },
                                Vector2 {
                                    X: origin_x + 4.0 * first,
                                    Y: origin_y + 4.0 * first,
                                },
                                accent,
                                1.6,
                                None,
                            );
                            if progress > 0.42 {
                                target.DrawLine(
                                    Vector2 {
                                        X: origin_x + 4.0,
                                        Y: origin_y + 4.0,
                                    },
                                    Vector2 {
                                        X: origin_x + 4.0 + 7.0 * second,
                                        Y: origin_y + 4.0 - 9.0 * second,
                                    },
                                    accent,
                                    1.6,
                                    None,
                                );
                            }
                        }
                    } else {
                        unsafe {
                            target.DrawRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: copy_rect.left + 3.0,
                                        top: copy_rect.top + 6.0,
                                        right: copy_rect.left + 11.0,
                                        bottom: copy_rect.top + 16.0,
                                    },
                                    radiusX: 2.0,
                                    radiusY: 2.0,
                                },
                                muted,
                                1.0,
                                None,
                            );
                            target.DrawRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: copy_rect.left + 6.0,
                                        top: copy_rect.top + 3.0,
                                        right: copy_rect.left + 14.0,
                                        bottom: copy_rect.top + 13.0,
                                    },
                                    radiusX: 2.0,
                                    radiusY: 2.0,
                                },
                                muted,
                                1.0,
                                None,
                            );
                        }
                    }
                    draw_text(
                        &self.dwrite,
                        target,
                        &self.formats.ui,
                        if copied || hovered { accent } else { muted },
                        if copied { "已复制" } else { "复制" },
                        copy_rect.left + 20.0,
                        copy_rect.top + 3.0,
                        copy_width - 20.0,
                    )?;
                    hit_regions.push(HitRegion {
                        rect: copy_rect,
                        action: HitAction::CopyCode(block_index),
                    });
                }
                y += box_height;
            } else {
                draw_spans(
                    target, &layout, block, 0, len, text_x, y, code_bg, &mark, accent,
                )?;
                if matches!(block.kind, BlockKind::Quote)
                    && y + layout_height > self.top()
                    && y < height
                {
                    unsafe {
                        target.FillRectangle(
                            &D2D_RECT_F {
                                left,
                                top: y + 3.,
                                right: left + 2.0,
                                bottom: y + layout_height - 3.,
                            },
                            &quote_line,
                        )
                    };
                }
                if y + layout_height > self.top() && y < height {
                    unsafe {
                        if self.search.open {
                            draw_search_term_highlights(
                                target,
                                &search_term,
                                &search_term_current,
                                active_match,
                                &layout,
                                search::in_span(&self.search.matches, block_index, 0, len),
                                left + inset,
                                y,
                                0,
                            );
                        }
                        draw_selection_highlight(
                            target,
                            selection_fill,
                            &layout,
                            left + inset,
                            y,
                            global_block_start,
                            len,
                            selection,
                        );
                        target.DrawTextLayout(
                            Vector2 {
                                X: left + inset,
                                Y: y,
                            },
                            &layout,
                            brush_ref,
                            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        )
                    };
                    text_regions.push(TextHitRegion {
                        link_origin: (!block.links.is_empty()).then_some((block_index, 0)),
                        rect: D2D_RECT_F {
                            left: left + inset,
                            top: y,
                            right: left + content_width,
                            bottom: y + layout_height,
                        },
                        layout: layout.clone(),
                        origin_x: left + inset,
                        origin_y: y,
                        global_start_utf16: global_block_start,
                        length_utf16: len,
                    });
                }
                y += layout_height;
            }
            y += bottom_gap;
        }
        Ok(total)
    }
}

fn wide(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain(Some(0)).collect()
}

fn set_user_class_value(key_path: &str, value_name: Option<&str>, value: &str) -> bool {
    let key_path = wide(key_path);
    let value_name = value_name.map(wide);
    let value = wide(value);
    let mut key = HKEY::default();
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key_path.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    if created.is_err() {
        return false;
    }
    let bytes = unsafe {
        std::slice::from_raw_parts(value.as_ptr().cast::<u8>(), value.len() * size_of::<u16>())
    };
    let result = unsafe {
        RegSetValueExW(
            key,
            value_name
                .as_ref()
                .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr())),
            None,
            REG_SZ,
            Some(bytes),
        )
    };
    let _ = unsafe { RegCloseKey(key) };
    result.is_ok()
}

fn register_markdown_file_icon() {
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let executable = executable.to_string_lossy();
    let app_icon = format!("\"{executable}\",0");
    let file_icon = format!("\"{executable}\",1");
    let command = format!("\"{executable}\" \"%1\"");
    let values = [
        (
            r"Software\Classes\Applications\MarkDown.exe\DefaultIcon",
            None,
            app_icon.as_str(),
        ),
        (
            r"Software\Classes\Applications\MarkDown.exe\shell\open\command",
            None,
            command.as_str(),
        ),
        (
            r"Software\Classes\Applications\MarkDown.exe\SupportedTypes",
            Some(".md"),
            "",
        ),
        (
            r"Software\Classes\Applications\MarkDown.exe\SupportedTypes",
            Some(".markdown"),
            "",
        ),
        (
            r"Software\Classes\MarkDown.Document\DefaultIcon",
            None,
            file_icon.as_str(),
        ),
        (
            r"Software\Classes\MarkDown.Document\shell\open\command",
            None,
            command.as_str(),
        ),
        (
            r"Software\Classes\.md\DefaultIcon",
            None,
            file_icon.as_str(),
        ),
        (
            r"Software\Classes\.markdown\DefaultIcon",
            None,
            file_icon.as_str(),
        ),
        (
            r"Software\Classes\.md\OpenWithProgids",
            Some("MarkDown.Document"),
            "",
        ),
        (
            r"Software\Classes\.markdown\OpenWithProgids",
            Some("MarkDown.Document"),
            "",
        ),
    ];
    if values
        .iter()
        .all(|(key, name, value)| set_user_class_value(key, *name, value))
    {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

fn color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xff) as f32 / 255.0,
        g: ((rgb >> 8) & 0xff) as f32 / 255.0,
        b: (rgb & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

fn color_with_alpha(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        a: alpha.clamp(0.0, 1.0),
        ..color(rgb)
    }
}

fn lerp_rgb(from: u32, to: u32, amount: f32) -> u32 {
    let t = amount.clamp(0.0, 1.0);
    let channel = |shift: u32| {
        let a = ((from >> shift) & 0xff) as f32;
        let b = ((to >> shift) & 0xff) as f32;
        (a + (b - a) * t).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

fn brush(target: &ID2D1DCRenderTarget, rgb: u32) -> Result<ID2D1SolidColorBrush> {
    unsafe { target.CreateSolidColorBrush(&color(rgb), None) }
}

fn brush_with_alpha(
    target: &ID2D1DCRenderTarget,
    rgb: u32,
    alpha: f32,
) -> Result<ID2D1SolidColorBrush> {
    unsafe { target.CreateSolidColorBrush(&color_with_alpha(rgb, alpha), None) }
}

fn system_animations_enabled() -> bool {
    let mut enabled = BOOL(1);
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && enabled.as_bool()
    }
}

unsafe fn update_dwm_theme(hwnd: HWND, dark: bool) {
    let enabled = BOOL::from(dark);
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&enabled).cast(),
            size_of_val(&enabled) as u32,
        )
    };
    let border_color: u32 = if dark { 0x005A4636 } else { 0x00BEB4AA };
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            std::ptr::from_ref(&border_color).cast(),
            size_of_val(&border_color) as u32,
        )
    };
}

fn text_layout(
    factory: &IDWriteFactory,
    format: &IDWriteTextFormat,
    value: &str,
    width: f32,
) -> Result<windows::Win32::Graphics::DirectWrite::IDWriteTextLayout> {
    let encoded: Vec<u16> = value.encode_utf16().collect();
    unsafe { factory.CreateTextLayout(&encoded, format, width.max(1.0), 16_000_000.0) }
}

fn layout_height(layout: &windows::Win32::Graphics::DirectWrite::IDWriteTextLayout) -> Result<f32> {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics)? };
    Ok(metrics.height.max(1.0))
}

fn text_range_rects(
    layout: &IDWriteTextLayout,
    start: u32,
    length: u32,
    origin_x: f32,
    origin_y: f32,
) -> Vec<D2D_RECT_F> {
    let mut count = 0_u32;
    let _ = unsafe { layout.HitTestTextRange(start, length, origin_x, origin_y, None, &mut count) };
    if count == 0 {
        return Vec::new();
    }
    let mut metrics = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
    if unsafe {
        layout.HitTestTextRange(
            start,
            length,
            origin_x,
            origin_y,
            Some(&mut metrics),
            &mut count,
        )
    }
    .is_err()
    {
        return Vec::new();
    }
    metrics
        .into_iter()
        .take(count as usize)
        .map(|metric| D2D_RECT_F {
            left: metric.left,
            top: metric.top,
            right: metric.left + metric.width.max(1.0),
            bottom: metric.top + metric.height.max(1.0),
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn draw_selection_highlight(
    target: &ID2D1DCRenderTarget,
    selection_brush: &ID2D1SolidColorBrush,
    layout: &IDWriteTextLayout,
    origin_x: f32,
    origin_y: f32,
    global_start: u32,
    text_length: u32,
    selection: Option<(u32, u32)>,
) {
    let Some((selection_start, selection_end)) = selection else {
        return;
    };
    let region_end = global_start.saturating_add(text_length);
    let start = selection_start.max(global_start);
    let end = selection_end.min(region_end);
    if start >= end {
        return;
    }
    for rect in text_range_rects(
        layout,
        start - global_start,
        end - start,
        origin_x,
        origin_y,
    ) {
        unsafe { target.FillRectangle(&rect, selection_brush) };
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_search_term_highlights(
    target: &ID2D1DCRenderTarget,
    normal: &ID2D1SolidColorBrush,
    current: &ID2D1SolidColorBrush,
    active: Option<u32>,
    layout: &IDWriteTextLayout,
    hits: &[search::Hit],
    origin_x: f32,
    origin_y: f32,
    prefix_utf16: u32,
) {
    for hit in hits {
        let start = hit.start - prefix_utf16;
        let length = hit.length;
        let brush = if active == Some(hit.start) {
            current
        } else {
            normal
        };
        for mut rect in text_range_rects(layout, start, length, origin_x, origin_y) {
            rect.left -= 1.5;
            rect.right += 1.5;
            rect.top -= 1.0;
            rect.bottom += 1.0;
            unsafe {
                target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect,
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    brush,
                );
            }
        }
    }
}

fn span_range(start: u32, length: u32, offset: u32, len: u32) -> Option<DWRITE_TEXT_RANGE> {
    let a = start.max(offset);
    let b = start.saturating_add(length).min(offset.saturating_add(len));
    (b > a).then(|| DWRITE_TEXT_RANGE {
        startPosition: a - offset,
        length: b - a,
    })
}

fn apply_inline_styles(
    layout: &IDWriteTextLayout,
    block: &Block,
    offset: u32,
    len: u32,
    z: f32,
) -> Result<()> {
    for s in &block.styles {
        let Some(range) = span_range(s.start_utf16, s.length_utf16, offset, len) else {
            continue;
        };
        unsafe {
            match s.kind {
                InlineStyleKind::Strong => layout.SetFontWeight(
                    windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_BOLD,
                    range,
                )?,
                InlineStyleKind::Emphasis => {
                    layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range)?
                }
                InlineStyleKind::Underline => layout.SetUnderline(true, range)?,
                InlineStyleKind::Strikethrough => layout.SetStrikethrough(true, range)?,
                InlineStyleKind::Highlight => {}
                InlineStyleKind::Code => {
                    layout.SetFontFamilyName(w!("Consolas"), range)?;
                    if !matches!(block.kind, BlockKind::Heading(_)) {
                        layout.SetFontSize(17.5 * z, range)?;
                    }
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_spans(
    target: &ID2D1DCRenderTarget,
    layout: &IDWriteTextLayout,
    b: &Block,
    offset: u32,
    len: u32,
    x: f32,
    y: f32,
    code: &ID2D1SolidColorBrush,
    highlight: &ID2D1SolidColorBrush,
    accent: &ID2D1SolidColorBrush,
) -> Result<()> {
    for s in &b.styles {
        let fill = match s.kind {
            InlineStyleKind::Code => code,
            InlineStyleKind::Highlight => highlight,
            _ => continue,
        };
        let Some(r) = span_range(s.start_utf16, s.length_utf16, offset, len) else {
            continue;
        };
        for mut rect in text_range_rects(layout, r.startPosition, r.length, x, y) {
            let dy = (rect.bottom - rect.top) * 0.09;
            rect.top += dy;
            rect.bottom -= dy;
            rect.left -= 2.;
            rect.right += 2.;
            unsafe {
                target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect,
                        radiusX: 4.,
                        radiusY: 4.,
                    },
                    fill,
                );
            }
        }
    }
    for link in &b.links {
        if let Some(range) = span_range(link.start_utf16, link.length_utf16, offset, len) {
            unsafe {
                layout.SetUnderline(true, range)?;
                layout.SetDrawingEffect(accent, range)?;
            }
        }
    }
    Ok(())
}

fn apply_json_highlighting(
    layout: &IDWriteTextLayout,
    source: &str,
    key_brush: &ID2D1SolidColorBrush,
    string_brush: &ID2D1SolidColorBrush,
    number_brush: &ID2D1SolidColorBrush,
) -> Result<()> {
    use crate::json::{self, Token};
    for (token, start, length) in json::spans(source) {
        let brush = match token {
            Token::Key => key_brush,
            Token::String => string_brush,
            Token::Number => number_brush,
        };
        unsafe {
            layout.SetDrawingEffect(
                brush,
                DWRITE_TEXT_RANGE {
                    startPosition: start,
                    length,
                },
            )?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    factory: &IDWriteFactory,
    target: &ID2D1DCRenderTarget,
    format: &IDWriteTextFormat,
    brush: &ID2D1SolidColorBrush,
    value: &str,
    x: f32,
    y: f32,
    width: f32,
) -> Result<()> {
    let layout = text_layout(factory, format, value, width)?;
    unsafe {
        target.DrawTextLayout(
            Vector2 { X: x, Y: y },
            &layout,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        )
    };
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_single_line_ellipsis(
    factory: &IDWriteFactory,
    target: &ID2D1DCRenderTarget,
    format: &IDWriteTextFormat,
    brush: &ID2D1SolidColorBrush,
    value: &str,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
) -> Result<()> {
    let layout = ellipsis_layout(factory, format, value, width, height)?;
    unsafe {
        target.DrawTextLayout(
            Vector2 { X: x, Y: y },
            &layout,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
    }
    Ok(())
}
fn ellipsis_layout(
    factory: &IDWriteFactory,
    format: &IDWriteTextFormat,
    value: &str,
    width: f32,
    height: f32,
) -> Result<IDWriteTextLayout> {
    let layout = text_layout(factory, format, value, width)?;
    let ellipsis = unsafe { factory.CreateEllipsisTrimmingSign(format)? };
    let trimming = DWRITE_TRIMMING {
        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
        delimiter: 0,
        delimiterCount: 0,
    };
    unsafe {
        layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        layout.SetMaxHeight(height.max(1.0))?;
        layout.SetTrimming(&trimming, &ellipsis)?;
    }
    Ok(layout)
}

#[allow(clippy::too_many_arguments)]
fn draw_text_centered(
    factory: &IDWriteFactory,
    target: &ID2D1DCRenderTarget,
    format: &IDWriteTextFormat,
    brush: &ID2D1SolidColorBrush,
    value: &str,
    rect: D2D_RECT_F,
) -> Result<()> {
    let layout = text_layout(factory, format, value, rect.right - rect.left)?;
    unsafe {
        layout.SetMaxHeight((rect.bottom - rect.top).max(1.0))?;
        layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        layout.SetParagraphAlignment(
            windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        target.DrawTextLayout(
            Vector2 {
                X: rect.left,
                Y: rect.top,
            },
            &layout,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
    }
    Ok(())
}

fn draw_close_icon(
    target: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    rect: D2D_RECT_F,
    pressed: bool,
) {
    let center_x = (rect.left + rect.right) * 0.5;
    let center_y = (rect.top + rect.bottom) * 0.5 + if pressed { 1.0 } else { 0.0 };
    let radius = 4.5;
    unsafe {
        target.DrawLine(
            Vector2 {
                X: center_x - radius,
                Y: center_y - radius,
            },
            Vector2 {
                X: center_x + radius,
                Y: center_y + radius,
            },
            brush,
            1.35,
            None,
        );
        target.DrawLine(
            Vector2 {
                X: center_x + radius,
                Y: center_y - radius,
            },
            Vector2 {
                X: center_x - radius,
                Y: center_y + radius,
            },
            brush,
            1.35,
            None,
        );
    }
}

unsafe fn invalidate(hwnd: HWND) {
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

unsafe fn invalidate_top_bar(hwnd: HWND) {
    let mut rect = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rect) }.is_err() {
        return;
    }
    rect.bottom = TOP_BAR as i32;
    let _ = unsafe { InvalidateRect(Some(hwnd), Some(&rect), false) };
    let _ = unsafe { UpdateWindow(hwnd) };
}

unsafe fn state_mut(hwnd: HWND) -> Option<&'static mut AppState> {
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut AppState;
    unsafe { pointer.as_mut() }
}

fn signed_low(value: isize) -> i32 {
    (value as u16 as i16) as i32
}

fn signed_high(value: isize) -> i32 {
    ((value >> 16) as u16 as i16) as i32
}

fn caption_button_at(x: f32, y: f32, width: f32) -> Option<CaptionButton> {
    if !(0.0..TOP_BAR).contains(&y) || x < width - WINDOW_BUTTON * 3.0 || x >= width {
        return None;
    }
    let index = ((x - (width - WINDOW_BUTTON * 3.0)) / WINDOW_BUTTON).floor() as i32;
    match index {
        0 => Some(CaptionButton::Minimize),
        1 => Some(CaptionButton::Maximize),
        2 => Some(CaptionButton::Close),
        _ => None,
    }
}

unsafe fn activate_caption_button(hwnd: HWND, button: CaptionButton) {
    match button {
        CaptionButton::Minimize => {
            let _ = unsafe {
                PostMessageW(
                    Some(hwnd),
                    WM_SYSCOMMAND,
                    WPARAM(SC_MINIMIZE as usize),
                    LPARAM(0),
                )
            };
        }
        CaptionButton::Maximize => {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_TOGGLE_MAXIMIZE, WPARAM(0), LPARAM(0)) };
        }
        CaptionButton::Close => {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
}

fn settings_panel_rect(width: f32, height: f32) -> D2D_RECT_F {
    let panel_width = 920.0_f32.min((width - 32.0).max(340.0));
    let panel_height = 606.0_f32.min((height - TOP_BAR - 24.0).max(340.0));
    let left = (width - panel_width) * 0.5;
    let top = TOP_BAR + ((height - TOP_BAR - panel_height) * 0.5).max(12.);
    D2D_RECT_F {
        left,
        top,
        right: left + panel_width,
        bottom: top + panel_height,
    }
}

fn empty_open_button_rect(width: f32, height: f32) -> D2D_RECT_F {
    let width = width + rail::W;
    let button_width = 132.0;
    let button_height = 42.0;
    let center_y = TOP_BAR + (height - TOP_BAR) * 0.5 - 18.0;
    D2D_RECT_F {
        left: (width - button_width) * 0.5,
        top: center_y - button_height * 0.5,
        right: (width + button_width) * 0.5,
        bottom: center_y + button_height * 0.5,
    }
}

fn search_panel_rect(width: f32, overlay_top: f32) -> D2D_RECT_F {
    air::rect(
        rail::W + 12.,
        overlay_top + 52.,
        air::sidebar_width(width) - 24.,
        40.,
    )
}

fn point_in_rect(x: f32, y: f32, rect: D2D_RECT_F) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

unsafe fn open_dialog(hwnd: HWND) -> Option<PathBuf> {
    let mut file = vec![0_u16; 32_768];
    let filter = wide("Markdown 文件 (*.md;*.markdown)\0*.md;*.markdown\0所有文件 (*.*)\0*.*\0");
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog).as_bool() } {
        let length = file.iter().position(|&c| c == 0).unwrap_or(file.len());
        Some(PathBuf::from(String::from_utf16_lossy(&file[..length])))
    } else {
        None
    }
}

fn same_file(left: &Path, right: &Path) -> bool {
    if left.as_os_str().is_empty() || right.as_os_str().is_empty() {
        return false;
    }
    let left = fs::canonicalize(left).unwrap_or_else(|_| left.to_path_buf());
    let right = fs::canonicalize(right).unwrap_or_else(|_| right.to_path_buf());
    left.as_os_str().eq_ignore_ascii_case(right.as_os_str())
}

unsafe fn release_document_editor(document: &mut Document) {
    if !document.editor_ime.is_invalid() {
        if !document.editor.is_invalid() {
            let _ = unsafe { ImmAssociateContext(document.editor, HIMC::default()) };
        }
        let _ = unsafe { ImmDestroyContext(document.editor_ime) };
        document.editor_ime = HIMC::default();
    }
    if !document.editor.is_invalid() {
        let _ = unsafe { DestroyWindow(document.editor) };
        document.editor = HWND::default();
    }
}

unsafe fn save_dialog(hwnd: HWND, path: &Path) -> Option<PathBuf> {
    let mut file = vec![0_u16; 32_768];
    let initial = if path.as_os_str().is_empty() {
        "未命名.md".into()
    } else {
        path.to_string_lossy()
    };
    let initial = wide(&initial);
    let length = initial.len().min(file.len());
    file[..length].copy_from_slice(&initial[..length]);
    let filter = wide("Markdown 文件 (*.md;*.markdown)\0*.md;*.markdown\0所有文件 (*.*)\0*.*\0");
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrDefExt: w!("md"),
        Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetSaveFileNameW(&mut dialog).as_bool() } {
        let length = file.iter().position(|&c| c == 0).unwrap_or(file.len());
        Some(PathBuf::from(String::from_utf16_lossy(&file[..length])))
    } else {
        None
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_DROPFILES => {
            if let Some(s) = unsafe { state_mut(hwnd) } {
                s.dropped(windows::Win32::UI::Shell::HDROP(wparam.0 as *mut _))
            }
            LRESULT(0)
        }
        WM_SYSKEYDOWN if matches!(wparam.0, 0x25 | 0x27) => {
            if let Some(s) = unsafe { state_mut(hwnd) } {
                s.navigate(wparam.0 == 0x27)
            }
            LRESULT(0)
        }
        WM_XBUTTONUP => {
            if let Some(s) = unsafe { state_mut(hwnd) } {
                s.navigate(wparam.0 >> 16 == 2)
            }
            LRESULT(1)
        }
        WM_ACTIVATE if (wparam.0 & 0xffff) == 0 => {
            if let Some(s) = unsafe { state_mut(hwnd) } {
                s.dismiss_menu();
                if s.desk.fonts.is_open() {
                    s.desk.fonts.close();
                    unsafe { invalidate(hwnd) }
                }
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_RBUTTONUP => {
            if let Some(s) = unsafe { state_mut(hwnd) } {
                let x = signed_low(lparam.0) as f32;
                let y = signed_high(lparam.0) as f32;
                let mut r = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut r) };
                s.dismiss_menu();
                if y < TOP_BAR
                    && let Some(ControlId::Tab(i) | ControlId::TabClose(i)) =
                        s.control_at(x, y, r.right as f32, r.bottom as f32)
                {
                    s.menu(Some(i), x, y + 4.);
                }
            }
            LRESULT(0)
        }
        WM_REPLACE => {
            if let Some(s) = unsafe { state_mut(hwnd) }
                && let Err(e) = s.open_replace()
            {
                unsafe { s.show_toast(e) }
            }
            LRESULT(0)
        }
        WM_COPYDATA => {
            let copy = unsafe { (lparam.0 as *const COPYDATASTRUCT).as_ref() };
            if let Some(copy) = copy
                && copy.dwData == COPYDATA_OPEN_DOCUMENT
                && copy.cbData >= 2
                && copy.cbData % 2 == 0
                && !copy.lpData.is_null()
            {
                let units = unsafe {
                    std::slice::from_raw_parts(
                        copy.lpData.cast::<u16>(),
                        copy.cbData as usize / size_of::<u16>(),
                    )
                };
                let length = units
                    .iter()
                    .position(|unit| *unit == 0)
                    .unwrap_or(units.len());
                if length > 0
                    && let Some(state) = unsafe { state_mut(hwnd) }
                {
                    state.dismiss_menu();
                    state.desk.focus = false;
                    state.open_document(PathBuf::from(std::ffi::OsString::from_wide(
                        &units[..length],
                    )));
                    unsafe { invalidate(hwnd) };
                    return LRESULT(1);
                }
            }
            LRESULT(0)
        }
        WM_NCCREATE => {
            let create = lparam.0 as *const CREATESTRUCTW;
            if create.is_null() {
                return LRESULT(0);
            }
            let state = unsafe { (*create).lpCreateParams.cast::<AppState>() };
            unsafe {
                (*state).hwnd = hwnd;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            }
            LRESULT(1)
        }
        WM_GETMINMAXINFO => {
            let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut monitor_info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !monitor.is_invalid()
                && unsafe { GetMonitorInfoW(monitor, &mut monitor_info) }.as_bool()
            {
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                info.ptMaxPosition.x = monitor_info.rcWork.left - monitor_info.rcMonitor.left;
                info.ptMaxPosition.y = monitor_info.rcWork.top - monitor_info.rcMonitor.top;
                info.ptMaxSize.x = monitor_info.rcWork.right - monitor_info.rcWork.left;
                info.ptMaxSize.y = monitor_info.rcWork.bottom - monitor_info.rcWork.top;
                info.ptMaxTrackSize = info.ptMaxSize;
                info.ptMinTrackSize.x = 680;
                info.ptMinTrackSize.y = 600;
            }
            LRESULT(0)
        }
        WM_ENABLE => {
            // MessageBox can omit WM_ENTERIDLE. Its modal loop still pumps timers.
            unsafe {
                if wparam.0 == 0 {
                    SetTimer(Some(hwnd), DIALOG_TIMER, 30, None);
                } else {
                    let _ = KillTimer(Some(hwnd), DIALOG_TIMER);
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
        }
        WM_TIMER if wparam.0 == DIALOG_TIMER => {
            unsafe {
                let popup = GetLastActivePopup(hwnd);
                if popup != hwnd && IsWindowVisible(popup).as_bool() {
                    chrome::center_dialog(popup);
                    let _ = KillTimer(Some(hwnd), DIALOG_TIMER);
                }
            }
            LRESULT(0)
        }
        WM_ENTERIDLE if wparam.0 == 0 && lparam.0 != 0 => {
            chrome::center_dialog(HWND(lparam.0 as *mut _));
            LRESULT(0)
        }
        WM_NCACTIVATE => unsafe { DefWindowProcW(hwnd, message, wparam, LPARAM(-1)) },
        WM_NCCALCSIZE => LRESULT(0),
        WM_NCHITTEST => {
            let mut window = RECT::default();
            let _ = unsafe { GetWindowRect(hwnd, &mut window) };
            let x = signed_low(lparam.0);
            let y = signed_high(lparam.0);
            // A maximized window has no sizing grip. Give the top and right
            // screen edges to the caption buttons, including the last pixel.
            let border = if unsafe { IsZoomed(hwnd) }.as_bool() {
                0
            } else {
                7
            };
            let on_left = x < window.left + border;
            let on_right = x >= window.right - border;
            let on_top = y < window.top + border;
            let on_bottom = y >= window.bottom - border;
            if on_top && on_left {
                return LRESULT(HTTOPLEFT as isize);
            }
            if on_top && on_right {
                return LRESULT(HTTOPRIGHT as isize);
            }
            if on_bottom && on_left {
                return LRESULT(HTBOTTOMLEFT as isize);
            }
            if on_bottom && on_right {
                return LRESULT(HTBOTTOMRIGHT as isize);
            }
            if on_left {
                return LRESULT(HTLEFT as isize);
            }
            if on_right {
                return LRESULT(HTRIGHT as isize);
            }
            if on_top {
                return LRESULT(HTTOP as isize);
            }
            if on_bottom {
                return LRESULT(HTBOTTOM as isize);
            }

            if let Some(s) = unsafe { state_mut(hwnd) }
                && (s.desk.focus
                    || s.desk.popup.is_some()
                    || point_in_rect(
                        (x - window.left) as f32,
                        (y - window.top) as f32,
                        workspace::logo((window.right - window.left) as f32),
                    ))
            {
                return LRESULT(HTCLIENT as isize);
            }
            if y < window.top + TOP_BAR as i32 {
                // Caption buttons are real client controls. This avoids the
                // unreliable WS_POPUP/non-client click path and lets us render
                // consistent hover feedback.
                if x - window.left >= air::tools_start((window.right - window.left) as f32) as i32 {
                    return LRESULT(HTCLIENT as isize);
                }
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    let client_width = (window.right - window.left).max(1) as f32;
                    let geometry = state.tab_geometry(client_width);
                    let client_x = x - window.left;
                    let client_y = y - window.top;
                    let px = client_x as f32;
                    if client_y < 6
                        || (px >= air::plus(geometry).right && px < air::tools_start(client_width))
                        || (px >= rail::W && px < air::tab_origin(client_width))
                    {
                        return LRESULT(HTCAPTION as isize);
                    }
                }
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_TOGGLE_MAXIMIZE => {
            let command = if unsafe { IsZoomed(hwnd).as_bool() } {
                SC_RESTORE
            } else {
                SC_MAXIMIZE
            };
            let _ = unsafe {
                PostMessageW(
                    Some(hwnd),
                    WM_SYSCOMMAND,
                    WPARAM(command as usize),
                    LPARAM(0),
                )
            };
            LRESULT(0)
        }
        WM_TOGGLE_EDIT_MODE => {
            if let Some(state) = unsafe { state_mut(hwnd) }
                && let Err(message) = unsafe { state.toggle_edit_mode() }
            {
                let message = wide(&message);
                let _ = unsafe {
                    MessageBoxW(
                        Some(hwnd),
                        PCWSTR(message.as_ptr()),
                        APP_TITLE,
                        MB_OK | MB_ICONERROR,
                    )
                };
            }
            LRESULT(0)
        }
        WM_SAVE_EDIT => {
            if let Some(state) = unsafe { state_mut(hwnd) }
                && let Err(message) = unsafe { state.save_active_draft() }
            {
                let message = wide(&message);
                let _ = unsafe {
                    MessageBoxW(
                        Some(hwnd),
                        PCWSTR(message.as_ptr()),
                        APP_TITLE,
                        MB_OK | MB_ICONERROR,
                    )
                };
            }
            LRESULT(0)
        }
        WM_NEW_DOCUMENT | WM_SAVE_AS => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                let result = if message == WM_NEW_DOCUMENT {
                    unsafe { state.new_document() }
                } else {
                    unsafe { state.save_document(state.active, true) }.map(|_| ())
                };
                if let Err(error) = result {
                    let text = wide(&error);
                    unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            PCWSTR(text.as_ptr()),
                            APP_TITLE,
                            MB_OK | MB_ICONERROR,
                        )
                    };
                }
            }
            LRESULT(0)
        }
        WM_TOGGLE_THEME => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                state.toggle_theme();
            }
            LRESULT(0)
        }
        WM_OPEN_SEARCH => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                unsafe { state.open_search() };
                unsafe { invalidate(hwnd) };
            }
            LRESULT(0)
        }
        WM_CLOSE_SEARCH => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                unsafe { state.close_search() };
                unsafe { invalidate(hwnd) };
            }
            LRESULT(0)
        }
        WM_SEARCH_NEXT => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                state.next_search_result();
                state.jump_to_search_result(rect.right.max(1) as f32);
                unsafe { invalidate(hwnd) };
            }
            LRESULT(0)
        }
        WM_SEARCH_PREVIOUS => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                state.previous_search_result();
                state.jump_to_search_result(rect.right.max(1) as f32);
                unsafe { invalidate(hwnd) };
            }
            LRESULT(0)
        }
        WM_NOTIFY => {
            if lparam.0 != 0
                && unsafe { (*(lparam.0 as *const windows::Win32::UI::Controls::NMHDR)).code }
                    == 0x702
            // EN_SELCHANGE
            {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), rail::CARET, WPARAM(0), LPARAM(0));
                }
            }
            LRESULT(0)
        }
        rail::CARET => {
            if let Some(s) = unsafe { state_mut(hwnd) } {
                s.sync_caret(false)
            }
            LRESULT(0)
        }
        WM_EDITOR_CHANGED => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                state.editor_refresh_pending = false;
                if let Err(error) = unsafe { state.refresh_editor_state() } {
                    state.desk.pending_match = None;
                    unsafe { state.show_toast(&error) };
                    return LRESULT(0);
                }
                if state.editing && state.desk.source.pending {
                    unsafe {
                        SetTimer(Some(hwnd), rail::SOURCE_TIMER, 180, None);
                    }
                }
                if state.search.open {
                    state.update_search();
                    if let Some(after) = state.desk.pending_match.take() {
                        let next = state
                            .search
                            .editor_matches
                            .partition_point(|r| r.start < after as i32);
                        if next < state.search.editor_matches.len() {
                            state.search.current = next;
                        }
                        state.jump_to_search_result(0.);
                    }
                    unsafe { invalidate(hwnd) };
                }
                unsafe { invalidate_top_bar(hwnd) };
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                let source = HWND(lparam.0 as *mut _);
                let notification = ((wparam.0 >> 16) & 0xFFFF) as u32;
                if state.editing
                    && !state.loading_edit_text
                    && source == state.edit_control
                    && notification == EN_CHANGE
                {
                    // Rich Edit can notify during an undo transaction. Read the
                    // final text after its native handler returns, not reentrantly.
                    if !state.editor_refresh_pending {
                        state.editor_refresh_pending = true;
                        let _ = unsafe {
                            PostMessageW(Some(hwnd), WM_EDITOR_CHANGED, WPARAM(0), LPARAM(0))
                        };
                    }
                } else if state.search.open
                    && [state.search_control, state.desk.replacement].contains(&source)
                    && matches!(notification, EN_SETFOCUS | EN_KILLFOCUS)
                {
                    unsafe { invalidate(hwnd) };
                } else if !state.loading_search_text
                    && source == state.search_control
                    && notification == EN_CHANGE
                {
                    state.sync_search_query();
                    unsafe { invalidate(hwnd) };
                }
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            if let Some(state) = unsafe { state_mut(hwnd) }
                && [state.search_control, state.desk.replacement]
                    .contains(&HWND(lparam.0 as *mut _))
            {
                let hdc = HDC(wparam.0 as *mut _);
                let (foreground, background, brush) = if state.dark {
                    (
                        COLORREF(0x00F0EDE8),
                        COLORREF(0x002D2620),
                        state.search_brush_dark,
                    )
                } else {
                    (
                        COLORREF(0x00231F1B),
                        COLORREF(0x00FCF9F7),
                        state.search_brush_light,
                    )
                };
                let _ = unsafe { SetTextColor(hdc, foreground) };
                let _ = unsafe { SetBkColor(hdc, background) };
                return LRESULT(brush.0 as isize);
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_SIZE => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                state.desk.fonts.close();
                let mut rect = RECT::default();
                if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                    unsafe { state.resize_edit_control(rect.right, rect.bottom) };
                    unsafe { state.position_search_control(rect.right) };
                    if state.desk.popup.is_some() {
                        state.clip_editor(rect.right as f32, rect.bottom as f32);
                    }
                }
            }
            unsafe { invalidate(hwnd) };
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let suggested = lparam.0 as *const RECT;
            if !suggested.is_null() {
                let rect = unsafe { *suggested };
                let _ = unsafe {
                    SetWindowPos(
                        hwnd,
                        None,
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                        SWP_NOACTIVATE | SWP_NOZORDER,
                    )
                };
            }
            if let Some(state) = unsafe { state_mut(hwnd) } {
                unsafe { state.rebuild_edit_font() };
                state.target = None;
                state.desk.edit_backdrop = None;
            }
            unsafe { invalidate(hwnd) };
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                state.animations_enabled = system_animations_enabled();
                if !state.animations_enabled {
                    state.toc_animation = None;
                    if !state.toc_target_open {
                        state.toc_open = false;
                        state.resize_source();
                    }
                    state.settings_surface_animation = None;
                    if !state.settings_target_open && state.settings_open {
                        state.close_settings_immediately();
                    }
                    state.settings_animation = None;
                    state.settings_tab_animation = None;
                    state.interaction.hover_motions.clear();
                    let _ = unsafe { KillTimer(Some(hwnd), UI_MOTION_TIMER) };
                    unsafe { invalidate(hwnd) };
                }
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_PAINT => {
            let mut paint: PAINTSTRUCT = unsafe { zeroed() };
            let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
            if let Some(state) = unsafe { state_mut(hwnd) } {
                let _ = unsafe { state.paint(hdc) };
            }
            let _ = unsafe { EndPaint(hwnd, &paint) };
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN => {
            let x = signed_low(lparam.0) as f32;
            let y = signed_high(lparam.0) as f32;
            let mut rect = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut rect) };
            let width = rect.right.max(1) as f32;
            let height = rect.bottom.max(1) as f32;
            if let Some(state) = unsafe { state_mut(hwnd) } {
                if state.settings_open {
                    state.interaction.keyboard_focus = None;
                    let panel = settings_panel_rect(width, height);
                    if state.desk.fonts.is_open() && state.desk.fonts.hit(panel, x, y).is_none() {
                        state.desk.fonts.close();
                        unsafe { invalidate(hwnd) }
                        // Dismiss without moving a slider or changing a preset underneath.
                        if !matches!(
                            typography::hit(panel, x, y, state.settings_page),
                            Some(
                                ControlId::SettingsClose
                                    | ControlId::SettingsTab(_)
                                    | ControlId::Type(3..=5 | 18 | 19)
                            )
                        ) && caption_button_at(x, y, width).is_none()
                        {
                            return LRESULT(0);
                        }
                    }
                }
                if state.desk.popup.is_some()
                    && !matches!(
                        state.control_at(x, y, width, height),
                        Some(ControlId::Popup(_))
                    )
                {
                    state.dismiss_menu();
                    return LRESULT(0);
                }
                if !state.desk.focus
                    && let Some(button) = caption_button_at(x, y, width)
                {
                    state.caption_pressed = Some(button);
                    state.caption_hover = Some(button);
                    unsafe { SetCapture(hwnd) };
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                let tool = rail::hit(x, y, height);
                if state.search.open
                    && !state.settings_open
                    && tool != Some(ControlId::ToolSearch)
                    && !state
                        .toc_geometry(width, height)
                        .is_some_and(|g| point_in_rect(x, y, g.panel))
                {
                    unsafe {
                        state.close_search();
                        invalidate(hwnd);
                    }
                    if tool == Some(ControlId::TocLauncher) && state.toc_open {
                        return LRESULT(0);
                    }
                }
                if let Some(control) = state.control_at(x, y, width, height) {
                    if control == ControlId::FontTrack {
                        state
                            .desk
                            .fonts
                            .press_track(settings_panel_rect(width, height), y);
                    }
                    if let ControlId::Slide(i) = control {
                        state.desk.slider = Some(i);
                        state.move_slider(i, x, settings_panel_rect(width, height));
                    }
                    if let ControlId::Tab(i) = control {
                        state.desk.drag = Some((i, x, None));
                    }
                    state.interaction.pressed = Some(control);
                    unsafe { SetCapture(hwnd) };
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                if state.preview_image.is_some() || state.remote_prompt.is_some() {
                    return LRESULT(0);
                }
                if state.settings_open {
                    return LRESULT(0);
                }
                if (state.search.open || state.toc_open && state.toc_animation.is_none())
                    && let Some(geometry) = state.toc_geometry(width, height)
                    && let (Some(track), Some(thumb)) = (geometry.track, geometry.thumb)
                    && x >= track.left - 5.0
                    && x <= geometry.panel.right
                    && y >= track.top
                    && y <= track.bottom
                {
                    let thumb_height = thumb.bottom - thumb.top;
                    let offset = if y >= thumb.top && y <= thumb.bottom {
                        y - thumb.top
                    } else {
                        thumb_height * 0.5
                    };
                    let travel = (track.bottom - track.top - thumb_height).max(1.0);
                    let thumb_top = (y - offset).clamp(track.top, track.bottom - thumb_height);
                    state.scroll_side(
                        (((thumb_top - track.top) / travel) * geometry.max_offset as f32).round()
                            as usize,
                    );
                    state.toc_scrollbar_drag_offset = Some(offset);
                    unsafe { SetCapture(hwnd) };
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                if !state.settings_open
                    && state.preview_image.is_none()
                    && let Some(metrics) = state.scrollbar_metrics(width, height)
                    && x >= metrics.track.left - 5.0
                    && x <= width
                    && y >= metrics.track.top
                    && y <= metrics.track.bottom
                {
                    let thumb_height = metrics.thumb.bottom - metrics.thumb.top;
                    let offset = if y >= metrics.thumb.top && y <= metrics.thumb.bottom {
                        y - metrics.thumb.top
                    } else {
                        thumb_height * 0.5
                    };
                    let travel = (metrics.track.bottom - metrics.track.top - thumb_height).max(1.0);
                    let thumb_top =
                        (y - offset).clamp(metrics.track.top, metrics.track.bottom - thumb_height);
                    if let Some(document) = state.active_document_mut() {
                        document.scroll =
                            ((thumb_top - metrics.track.top) / travel) * metrics.max_scroll;
                    }
                    if state.toc_open {
                        state.sync_toc_active_to_scroll(width);
                    }
                    state.scrollbar_drag_offset = Some(offset);
                    unsafe { SetCapture(hwnd) };
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                if (state.toc_open || state.search.open)
                    && state
                        .toc_geometry(width, height)
                        .is_some_and(|g| point_in_rect(x, y, g.panel))
                {
                    return LRESULT(0);
                }
                if !state.editing
                    && !state.settings_open
                    && !state.search.open
                    && y >= state.top()
                    && state.preview_image.is_none()
                    && state.remote_prompt.is_none()
                    && let Some(position) = state.text_position_at(x, y, false)
                {
                    state.desk.pressed_link = state.link_at(x, y).map(|url| (x, y, url.to_owned()));
                    state.selection_anchor = Some(position);
                    state.selection_focus = Some(position);
                    state.selecting_text = true;
                    unsafe { SetCapture(hwnd) };
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                if y >= state.top() {
                    state.clear_text_selection();
                    unsafe { invalidate(hwnd) };
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = signed_low(lparam.0) as f32;
            let y = signed_high(lparam.0) as f32;
            let mut rect = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut rect) };
            let width = rect.right.max(1) as f32;
            let height = rect.bottom.max(1) as f32;
            if let Some(state) = unsafe { state_mut(hwnd) } {
                if let Some((from, _, Some(to))) = state.desk.drag.take()
                    && (0.0..TOP_BAR).contains(&y)
                {
                    state.reorder(from, to);
                    state.interaction.pressed = None;
                    let _ = unsafe { ReleaseCapture() };
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                let pressed = state.caption_pressed.take();
                let pressed_control = state.interaction.pressed.take();
                let was_dragging = state.scrollbar_drag_offset.take().is_some()
                    || state.toc_scrollbar_drag_offset.take().is_some();
                let was_selecting = state.selecting_text;
                if was_selecting && let Some(position) = state.text_position_at(x, y, true) {
                    state.selection_focus = Some(position);
                }
                let link = state.desk.pressed_link.take().filter(|(sx, sy, url)| {
                    was_selecting
                        && state.selection_range().is_none()
                        && (sx - x).abs() < 4.
                        && (sy - y).abs() < 4.
                        && state.link_at(x, y) == Some(url.as_str())
                });
                state.selecting_text = false;
                if pressed.is_some() || pressed_control.is_some() || was_dragging || was_selecting {
                    let _ = unsafe { ReleaseCapture() };
                }
                if let Some((_, _, url)) = link {
                    state.follow_link(&url);
                }
                if let Some(button) = pressed
                    && caption_button_at(x, y, width) == Some(button)
                {
                    unsafe { activate_caption_button(hwnd, button) };
                }
                if let Some(control) = pressed_control
                    && state.control_at(x, y, width, height) == Some(control)
                {
                    unsafe { state.activate_control(control, width) };
                }
                unsafe { invalidate(hwnd) };
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                state.desk.slider = None;
                state.desk.fonts.stop_drag();
                state.desk.drag = None;
                state.desk.pressed_link = None;
                state.caption_pressed = None;
                state.interaction.pressed = None;
                state.scrollbar_drag_offset = None;
                state.toc_scrollbar_drag_offset = None;
                state.selecting_text = false;
                unsafe { invalidate(hwnd) };
            }
            LRESULT(0)
        }
        WM_MBUTTONDOWN => {
            let x = signed_low(lparam.0) as f32;
            let y = signed_high(lparam.0) as f32;
            if y < TOP_BAR
                && x >= 8.0
                && let Some(state) = unsafe { state_mut(hwnd) }
            {
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                if state.desk.focus || state.desk.popup.is_some() || state.settings_open {
                    return LRESULT(0);
                }
                let geometry = state.tab_geometry(rect.right.max(1) as f32);
                if let Some(slot) = geometry.slot(x) {
                    state.close_document(geometry.start + slot);
                    unsafe { invalidate(hwnd) };
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = signed_low(lparam.0) as f32;
            let y = signed_high(lparam.0) as f32;
            if let Some(state) = unsafe { state_mut(hwnd) } {
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                let width = rect.right.max(1) as f32;
                let height = rect.bottom.max(1) as f32;
                if state.desk.fonts.drag(settings_panel_rect(width, height), y) {
                    unsafe { invalidate(hwnd) }
                    return LRESULT(0);
                }
                if let Some(i) = state.desk.slider {
                    state.move_slider(i, x, settings_panel_rect(width, height));
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                state.drag_to(x, y, width);
                if state.selecting_text {
                    if let Some(position) = state.text_position_at(x, y, true) {
                        state.selection_focus = Some(position);
                    }
                    state.mouse_pos = Some((x, y));
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                if let Some(offset) = state.toc_scrollbar_drag_offset
                    && let Some(geometry) = state.toc_geometry(width, height)
                    && let (Some(track), Some(thumb)) = (geometry.track, geometry.thumb)
                {
                    let thumb_height = thumb.bottom - thumb.top;
                    let travel = (track.bottom - track.top - thumb_height).max(1.0);
                    let thumb_top = (y - offset).clamp(track.top, track.bottom - thumb_height);
                    state.scroll_side(
                        (((thumb_top - track.top) / travel) * geometry.max_offset as f32).round()
                            as usize,
                    );
                    state.mouse_pos = Some((x, y));
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                if let Some(offset) = state.scrollbar_drag_offset
                    && let Some(metrics) = state.scrollbar_metrics(width, height)
                {
                    let thumb_height = metrics.thumb.bottom - metrics.thumb.top;
                    let travel = (metrics.track.bottom - metrics.track.top - thumb_height).max(1.0);
                    let thumb_top =
                        (y - offset).clamp(metrics.track.top, metrics.track.bottom - thumb_height);
                    if let Some(document) = state.active_document_mut() {
                        document.scroll =
                            ((thumb_top - metrics.track.top) / travel) * metrics.max_scroll;
                    }
                    if state.toc_open {
                        state.sync_toc_active_to_scroll(width);
                    }
                    state.mouse_pos = Some((x, y));
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                let hover = caption_button_at(x, y, width);
                let next_control = state.control_at(x, y, width, height);
                let was_over_code = !state.settings_open
                    && state.mouse_pos.is_some_and(|(x, y)| {
                        state.code_boxes.iter().any(|b| point_in_rect(x, y, b.rect))
                    });
                let is_over_code = !state.settings_open
                    && state.code_boxes.iter().any(|b| point_in_rect(x, y, b.rect));
                state.mouse_pos = Some((x, y));
                unsafe { state.set_hot_control(next_control) };
                if let Ok(cursor) = unsafe {
                    LoadCursorW(
                        None,
                        if next_control.is_some() || state.link_at(x, y).is_some() {
                            IDC_HAND
                        } else {
                            IDC_ARROW
                        },
                    )
                } {
                    let _ = unsafe { SetCursor(Some(cursor)) };
                }
                if hover != state.caption_hover {
                    state.caption_hover = hover;
                    unsafe { invalidate(hwnd) };
                }
                if was_over_code != is_over_code {
                    unsafe { invalidate(hwnd) };
                }
                if is_over_code {
                    unsafe { invalidate(hwnd) };
                }
            }
            let mut tracking = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut tracking) };
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                let changed = state.caption_hover.is_some() || state.mouse_pos.is_some();
                state.caption_hover = None;
                state.mouse_pos = None;
                unsafe { state.set_hot_control(None) };
                if changed {
                    unsafe { invalidate(hwnd) };
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == rail::SOURCE_TIMER
                && let Some(s) = unsafe { state_mut(hwnd) }
            {
                s.update_source();
                return LRESULT(0);
            }
            if wparam.0 == UI_MOTION_TIMER
                && let Some(state) = unsafe { state_mut(hwnd) }
            {
                if !state.update_ui_motions() {
                    let _ = unsafe { KillTimer(Some(hwnd), UI_MOTION_TIMER) };
                }
                unsafe { invalidate(hwnd) };
            }
            if wparam.0 == COPY_FEEDBACK_TIMER
                && let Some(state) = unsafe { state_mut(hwnd) }
            {
                let finished = state
                    .copied_code
                    .is_some_and(|(_, started)| started.elapsed() >= Duration::from_millis(1500));
                if finished {
                    state.copied_code = None;
                    let _ = unsafe { KillTimer(Some(hwnd), COPY_FEEDBACK_TIMER) };
                }
                unsafe { invalidate(hwnd) };
            }
            if wparam.0 == FILE_WATCH_TIMER
                && let Some(state) = unsafe { state_mut(hwnd) }
                && (state.check_external_changes() || state.finish_remote_images())
            {
                if state.editing {
                    let mut rect = RECT::default();
                    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                    unsafe { state.resize_edit_control(rect.right, rect.bottom) };
                    if state.search.open {
                        unsafe { state.position_search_control(rect.right) };
                    }
                }
                unsafe { invalidate(hwnd) };
            }
            if wparam.0 == BACKGROUND_LOAD_TIMER
                && let Some(state) = unsafe { state_mut(hwnd) }
            {
                if state.finish_background_loads() {
                    unsafe { invalidate(hwnd) };
                }
                if state.loading_count == 0 {
                    let _ = unsafe { KillTimer(Some(hwnd), BACKGROUND_LOAD_TIMER) };
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                if state.desk.popup.is_some() {
                    return LRESULT(0);
                }
                if state.desk.fonts.is_open() {
                    state.desk.fonts.wheel((wparam.0 >> 16) as i16);
                    unsafe {
                        state.set_hot_control(None);
                        invalidate(hwnd)
                    }
                    return LRESULT(0);
                }
                if state.settings_open
                    || state.preview_image.is_some()
                    || state.remote_prompt.is_some()
                {
                    return LRESULT(0);
                }
                let delta = ((wparam.0 >> 16) as u16 as i16) as f32;
                let ctrl = wparam.0 & 8 != 0 || unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                let shift = wparam.0 & 4 != 0 || unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let mut client = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut client) };
                if ctrl {
                    let next = state.zoom + if delta > 0.0 { 0.1 } else { -0.1 };
                    unsafe { state.set_zoom(next) };
                } else if (state.toc_open || state.search.open)
                    && let Some(geometry) =
                        state.toc_geometry(client.right.max(1) as f32, client.bottom.max(1) as f32)
                    && state.mouse_pos.is_some_and(|(x, y)| {
                        x >= geometry.panel.left
                            && x < geometry.panel.right
                            && y >= geometry.panel.top
                            && y < geometry.panel.bottom
                    })
                {
                    state.scroll_side(toc_scroll_after_wheel(
                        state.side_scroll().min(geometry.max_offset),
                        geometry.max_offset,
                        delta,
                    ));
                    unsafe { invalidate(hwnd) };
                } else if shift
                    && let Some((x, y)) = state.mouse_pos
                    && let Some(b) = state
                        .code_boxes
                        .iter()
                        .find(|b| b.limit > 0. && point_in_rect(x, y, b.rect))
                        .cloned()
                {
                    if let Some(doc) = state.active_document_mut() {
                        let shift = doc.code_scroll.entry(b.index).or_default();
                        *shift = (shift.min(b.limit) - delta * 0.8).clamp(0., b.limit);
                        unsafe { invalidate(hwnd) };
                    }
                } else {
                    let max_scroll = state
                        .scrollbar_metrics(client.right.max(1) as f32, client.bottom.max(1) as f32)
                        .map_or(0.0, |metrics| metrics.max_scroll);
                    if let Some(document) = state.active_document_mut() {
                        document.pending_end = false;
                        document.scroll = (document.scroll - delta * 0.65).clamp(0.0, max_scroll);
                        unsafe { invalidate(hwnd) };
                    }
                    if state.toc_open {
                        state.sync_toc_active_to_scroll(client.right.max(1) as f32);
                    }
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
            if let Some(s) = unsafe { state_mut(hwnd) } {
                if s.desk.popup.is_some() {
                    s.menu_key(wparam.0 as u32);
                    return LRESULT(0);
                }
                if s.settings_open {
                    if ctrl || !s.settings_target_open {
                        return LRESULT(0);
                    }
                    if s.desk.fonts.is_open() && s.font_key(wparam.0 as u32) {
                        unsafe { invalidate(hwnd) }
                        return LRESULT(0);
                    }
                    if wparam.0 == 27 {
                        unsafe {
                            s.close_settings();
                            invalidate(hwnd)
                        }
                        return LRESULT(0);
                    }
                } else if wparam.0 == 0x7a
                    || (s.desk.focus
                        && wparam.0 == 27
                        && !s.search.open
                        && s.preview_image.is_none()
                        && s.remote_prompt.is_none())
                {
                    s.set_focus_mode(!s.desk.focus);
                    return LRESULT(0);
                }
            }
            if ctrl && wparam.0 as u32 == b'A' as u32 {
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    if state.editing && !state.edit_control.is_invalid() {
                        unsafe {
                            SendMessageW(
                                state.edit_control,
                                EDIT_SET_SELECTION,
                                Some(WPARAM(0)),
                                Some(LPARAM(-1)),
                            );
                        }
                    } else {
                        state.select_all_preview_text();
                        unsafe { invalidate(hwnd) };
                    }
                }
                return LRESULT(0);
            }
            if ctrl && wparam.0 as u32 == b'O' as u32 {
                if let Some(path) = unsafe { open_dialog(hwnd) }
                    && let Some(state) = unsafe { state_mut(hwnd) }
                {
                    state.open_document(path);
                    unsafe { invalidate(hwnd) };
                }
                return LRESULT(0);
            }
            if ctrl && wparam.0 as u32 == b'W' as u32 {
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    state.close_document(state.active);
                    unsafe { invalidate(hwnd) };
                }
                return LRESULT(0);
            }
            if ctrl && wparam.0 as u32 == b'L' as u32 {
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    state.toggle_theme();
                }
                return LRESULT(0);
            }
            if ctrl && wparam.0 as u32 == b'F' as u32 {
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    unsafe { state.open_search() };
                    unsafe { invalidate(hwnd) };
                }
                return LRESULT(0);
            }
            if ctrl
                && wparam.0 as u32 == b'C' as u32
                && let Some(state) = unsafe { state_mut(hwnd) }
                && !state.editing
                && let Some(selected_text) = state.selected_plain_text()
            {
                if clipboard::set_text(hwnd, &selected_text).is_ok() {
                    unsafe { state.show_toast("文本已复制") };
                    unsafe { invalidate(hwnd) };
                }
                return LRESULT(0);
            }
            if ctrl && wparam.0 as u32 == 0xBC {
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    unsafe { state.open_settings() };
                    unsafe { invalidate(hwnd) };
                }
                return LRESULT(0);
            }
            if ctrl && wparam.0 as u32 == b'0' as u32 {
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    unsafe { state.set_zoom(1.0) };
                }
                return LRESULT(0);
            }
            if !ctrl
                && let Some(state) = unsafe { state_mut(hwnd) }
                && state.settings_open
            {
                let key = wparam.0 as u32;
                if let Some(c) = state.interaction.keyboard_focus {
                    match (c, key) {
                        (ControlId::SettingsTab(page), 0x26 | 0x28) => {
                            let next = if key == 0x26 {
                                page.saturating_sub(1)
                            } else {
                                (page + 1).min(3)
                            };
                            let id = ControlId::SettingsTab(next);
                            state.interaction.keyboard_focus = Some(id);
                            unsafe {
                                state.activate_control(id, 0.);
                                invalidate(hwnd)
                            }
                            return LRESULT(0);
                        }
                        (ControlId::Type(i @ 3..=5), 0x28) => {
                            state.edit_type(i);
                            unsafe { invalidate(hwnd) }
                            return LRESULT(0);
                        }
                        (ControlId::Type(i @ 23..=26), 0x25..=0x28) => {
                            state.edit_type(
                                ((i - 1) & !1) + 1 + u8::from(matches!(key, 0x26 | 0x27)),
                            );
                            unsafe { invalidate(hwnd) }
                            return LRESULT(0);
                        }
                        (ControlId::Type(i @ 6..=17), 0x25..=0x28) => {
                            state.edit_type((i & !1) + u8::from(matches!(key, 0x26 | 0x27)));
                            unsafe { invalidate(hwnd) }
                            return LRESULT(0);
                        }
                        _ => (),
                    }
                }
                let controls = typography::controls(state.settings_page);
                if key == VK_TAB.0 as u32 {
                    let current = state
                        .interaction
                        .keyboard_focus
                        .and_then(|focus| controls.iter().position(|control| *control == focus));
                    let backwards = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let next = if backwards {
                        current
                            .unwrap_or(0)
                            .checked_sub(1)
                            .unwrap_or(controls.len() - 1)
                    } else {
                        current.map_or(0, |index| (index + 1) % controls.len())
                    };
                    state.interaction.keyboard_focus = Some(controls[next]);
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                if matches!(key, 0x0D | 0x20)
                    && let Some(control) = state.interaction.keyboard_focus
                {
                    let mut rect = RECT::default();
                    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                    unsafe { state.activate_control(control, rect.right.max(1) as f32) };
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                return LRESULT(0);
            }
            if !ctrl
                && let Some(state) = unsafe { state_mut(hwnd) }
                && state.toc_open
                && !state.editing
                && !state.search.open
                && state.toc_animation_progress() > 0.5
            {
                let key = wparam.0 as u32;
                let toc_len = state
                    .documents
                    .get(state.active)
                    .map_or(0, |document| document.toc.len());
                if matches!(key, 0x26 | 0x28) && toc_len > 0 {
                    let current = match state.interaction.keyboard_focus {
                        Some(ControlId::TocRow(row)) => row,
                        _ => state.toc_active_row.unwrap_or(0),
                    };
                    let next = if key == 0x26 {
                        current.saturating_sub(1)
                    } else {
                        current.saturating_add(1).min(toc_len - 1)
                    };
                    state.interaction.keyboard_focus = Some(ControlId::TocRow(next));
                    let mut rect = RECT::default();
                    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                    if let Some(g) = state.toc_geometry(rect.right as f32, rect.bottom as f32) {
                        state.toc_scroll = state
                            .toc_scroll
                            .min(next)
                            .max((next + 1).saturating_sub(g.visible_rows))
                            .min(g.max_offset);
                    }
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
                if key == 0x0D
                    && let Some(ControlId::TocRow(row)) = state.interaction.keyboard_focus
                {
                    let mut rect = RECT::default();
                    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                    unsafe {
                        state.activate_control(ControlId::TocRow(row), rect.right.max(1) as f32)
                    };
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
            }
            if ctrl && wparam.0 as u32 == VK_TAB.0 as u32 {
                if let Some(state) = unsafe { state_mut(hwnd) }
                    && !state.documents.is_empty()
                {
                    let backwards = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let next = if backwards {
                        state
                            .active
                            .checked_sub(1)
                            .unwrap_or(state.documents.len() - 1)
                    } else {
                        (state.active + 1) % state.documents.len()
                    };
                    state.activate_document(next);
                    unsafe { invalidate(hwnd) };
                }
                return LRESULT(0);
            }
            if wparam.0 as u32 == 0x0D {
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                if let Some(state) = unsafe { state_mut(hwnd) }
                    && state.search.open
                {
                    state.next_search_result();
                    state.jump_to_search_result(rect.right.max(1) as f32);
                    unsafe { invalidate(hwnd) };
                    return LRESULT(0);
                }
            }
            if !ctrl
                && matches!(wparam.0 as u32, 0x21 | 0x22 | 0x23 | 0x24 | 0x26 | 0x28)
                && let Some(state) = unsafe { state_mut(hwnd) }
                && !state.search.open
                && !state.settings_open
                && state.preview_image.is_none()
            {
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                let width = rect.right.max(1) as f32;
                let height = rect.bottom.max(1) as f32;
                let key = wparam.0 as u32;
                if state.toc_open
                    && state.mouse_pos.is_some_and(|(x, y)| {
                        state
                            .toc_geometry(width, height)
                            .is_some_and(|g| point_in_rect(x, y, g.panel))
                    })
                {
                    if let Some(geometry) = state.toc_geometry(width, height) {
                        let page = geometry.visible_rows.saturating_sub(1).max(1);
                        state.toc_scroll = match key {
                            0x24 => 0,
                            0x23 => geometry.max_offset,
                            0x21 => state.toc_scroll.saturating_sub(page),
                            0x22 => state
                                .toc_scroll
                                .saturating_add(page)
                                .min(geometry.max_offset),
                            0x26 => state.toc_scroll.saturating_sub(1),
                            0x28 => state.toc_scroll.saturating_add(1).min(geometry.max_offset),
                            _ => state.toc_scroll,
                        };
                    }
                } else {
                    let max_scroll = state
                        .scrollbar_metrics(width, height)
                        .map_or(0.0, |metrics| metrics.max_scroll);
                    let max_scroll = if key == 0x23 && !state.documents.is_empty() {
                        let doc = &state.documents[state.active];
                        state
                            .scroll_offset_for_block(doc.blocks.len(), width)
                            .map_or(max_scroll, |v| {
                                (v + 97.
                                    + TOP_BAR
                                    + if doc.external_changed {
                                        BANNER_HEIGHT
                                    } else {
                                        0.
                                    }
                                    - height)
                                    .max(0.)
                            })
                    } else {
                        max_scroll
                    };
                    let page = (height - TOP_BAR).max(80.0) * 0.85;
                    if let Some(document) = state.active_document_mut() {
                        document.pending_end = key == 0x23 && document.load.pending();
                        document.scroll = match key {
                            0x24 => 0.0,
                            0x23 => max_scroll,
                            0x21 => (document.scroll - page).max(0.0),
                            0x22 => (document.scroll + page).min(max_scroll),
                            0x26 => (document.scroll - 52.0).max(0.0),
                            0x28 => (document.scroll + 52.0).min(max_scroll),
                            _ => document.scroll,
                        };
                    }
                }
                if state.toc_open {
                    state.sync_toc_active_to_scroll(width);
                }
                unsafe { invalidate(hwnd) };
                return LRESULT(0);
            }
            if wparam.0 as u32 == 0x1B
                && let Some(state) = unsafe { state_mut(hwnd) }
                && (state.search.open
                    || state.toc_open
                    || state.settings_open
                    || state.selection_range().is_some()
                    || state.remote_prompt.is_some()
                    || state.preview_image.is_some())
            {
                if state.preview_image.is_some() {
                    state.preview_image = None;
                } else if state.remote_prompt.is_some() {
                    state.remote_prompt = None;
                } else if state.settings_open {
                    unsafe { state.close_settings() };
                } else if state.search.open {
                    unsafe { state.close_search() };
                } else if state.toc_open {
                    state.settings.show_outline = Some(false);
                    unsafe { state.close_toc() };
                } else {
                    state.clear_text_selection();
                }
                unsafe { invalidate(hwnd) };
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_CLOSE => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                if state.documents.len() > 1 {
                    let prompt = wide(&format!(
                        "确定关闭全部 {} 个标签页吗？",
                        state.documents.len()
                    ));
                    if unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            PCWSTR(prompt.as_ptr()),
                            APP_TITLE,
                            MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONQUESTION,
                        )
                    } != IDOK
                    {
                        return LRESULT(0);
                    }
                }
                if state.editing
                    && let Err(error) = unsafe { state.sync_editor_to_active() }
                {
                    unsafe { state.show_toast(&error) };
                    return LRESULT(0);
                }
                for index in 0..state.documents.len() {
                    match unsafe { state.confirm_close_document(index) } {
                        Ok(true) => (),
                        Ok(false) => return LRESULT(0),
                        Err(error) => {
                            let text = wide(&error);
                            unsafe {
                                MessageBoxW(
                                    Some(hwnd),
                                    PCWSTR(text.as_ptr()),
                                    APP_TITLE,
                                    MB_OK | MB_ICONERROR,
                                )
                            };
                            return LRESULT(0);
                        }
                    }
                }
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_DESTROY => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                unsafe { state.capture_window_placement() };
                state.persist_settings();
                if !state.edit_font.is_invalid() {
                    let _ = unsafe { DeleteObject(state.edit_font.into()) };
                    state.edit_font = HFONT::default();
                }
                for document in &mut state.documents {
                    unsafe { release_document_editor(document) };
                }
                if !state.search_font.is_invalid() {
                    let _ = unsafe { DeleteObject(state.search_font.into()) };
                    state.search_font = HFONT::default();
                }
                if !state.search_brush_light.is_invalid() {
                    let _ = unsafe { DeleteObject(state.search_brush_light.into()) };
                    state.search_brush_light = HBRUSH::default();
                }
                if !state.search_brush_dark.is_invalid() {
                    let _ = unsafe { DeleteObject(state.search_brush_dark.into()) };
                    state.search_brush_dark = HBRUSH::default();
                }
                if !state.desk.replace_ime.is_invalid() {
                    unsafe {
                        let _ = ImmAssociateContext(state.desk.replacement, HIMC::default());
                        let _ = ImmDestroyContext(state.desk.replace_ime);
                    }
                }
                if !state.search_ime.is_invalid() {
                    if !state.search_control.is_invalid() {
                        let _ =
                            unsafe { ImmAssociateContext(state.search_control, HIMC::default()) };
                    }
                    let _ = unsafe { ImmDestroyContext(state.search_ime) };
                    state.search_ime = HIMC::default();
                }
            }
            let _ = unsafe { KillTimer(Some(hwnd), FILE_WATCH_TIMER) };
            let _ = unsafe { KillTimer(Some(hwnd), BACKGROUND_LOAD_TIMER) };
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut AppState;
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            if !pointer.is_null() {
                drop(unsafe { Box::from_raw(pointer) });
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe fn forward_to_existing_window(paths: &[PathBuf], class_name: PCWSTR) -> bool {
    let Ok(existing) = (unsafe { FindWindowW(class_name, None) }) else {
        return false;
    };
    for path in paths {
        let path = if path.is_absolute() {
            path.clone()
        } else {
            std::env::current_dir()
                .map(|directory| directory.join(path))
                .unwrap_or_else(|_| path.clone())
        };
        let mut encoded: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let copy = COPYDATASTRUCT {
            dwData: COPYDATA_OPEN_DOCUMENT,
            cbData: (encoded.len() * size_of::<u16>()) as u32,
            lpData: encoded.as_mut_ptr().cast(),
        };
        unsafe {
            SendMessageW(
                existing,
                WM_COPYDATA,
                Some(WPARAM(0)),
                Some(LPARAM(std::ptr::from_ref(&copy) as isize)),
            )
        };
    }
    if unsafe { IsIconic(existing) }.as_bool() {
        let _ = unsafe { ShowWindow(existing, SW_RESTORE) };
    }
    let _ = unsafe { SetForegroundWindow(existing) };
    true
}

pub fn run(paths: Vec<PathBuf>) -> Result<()> {
    let started = Instant::now();
    unsafe {
        let class_name = if std::env::var_os("MARKDOWN_SKIP_REGISTRATION").is_some() {
            w!("MarkDown.Native.TestWindow")
        } else {
            CLASS_NAME
        };
        if forward_to_existing_window(&paths, class_name) {
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // Give the running application its own taskbar identity instead of the
        // Markdown document association identity. The taskbar then always uses
        // the window/EXE icon while Explorer can keep a separate file icon.
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("MarkDown.Reader"));
        // Ctrl+E exposes a native EDIT control, so the process must keep IME
        // composition enabled. WIC remains usable in this multithreaded apartment.
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;

        let module = GetModuleHandleW(None)?;
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        // Win32 MAKEINTRESOURCEW(1): this must be the literal pointer value 1.
        // `ptr::dangling::<u16>()` is address 2 because of alignment and would
        // accidentally load the Markdown document icon (resource ID 2).
        #[allow(clippy::manual_dangling_ptr)]
        let icon = LoadIconW(Some(module.into()), PCWSTR(1_usize as *const u16)).ok();
        let class = WNDCLASSW {
            hCursor: cursor,
            hIcon: icon.unwrap_or_default(),
            hInstance: module.into(),
            lpszClassName: class_name,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(window_proc),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            CoUninitialize();
            return Err(Error::from_thread());
        }

        let settings_path = Settings::path_beside_executable();
        let settings = Settings::load(&settings_path);
        let saved_geometry = match (
            settings.window_x,
            settings.window_y,
            settings.window_width,
            settings.window_height,
        ) {
            (Some(x), Some(y), Some(width), Some(height)) => Some(WindowGeometry {
                x,
                y,
                width,
                height,
            }),
            _ => None,
        };
        let monitor = if let Some(geometry) = saved_geometry {
            let rect = RECT {
                left: geometry.x,
                top: geometry.y,
                right: geometry.x.saturating_add(geometry.width),
                bottom: geometry.y.saturating_add(geometry.height),
            };
            MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromWindow(HWND::default(), MONITOR_DEFAULTTOPRIMARY)
        };
        let mut monitor_info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work_area = if GetMonitorInfoW(monitor, &mut monitor_info).as_bool() {
            monitor_info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }
        };
        let window_geometry = fit_window_to_work_area(saved_geometry, work_area);
        let start_maximized = settings.window_maximized;
        let state = Box::new(AppState::new(paths, started, settings, settings_path)?);
        let state_pointer = Box::into_raw(state);
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class_name,
            APP_TITLE,
            WS_POPUP
                | WS_THICKFRAME
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_SYSMENU
                | WS_CLIPCHILDREN,
            window_geometry.x,
            window_geometry.y,
            window_geometry.width,
            window_geometry.height,
            None,
            None,
            Some(module.into()),
            Some(state_pointer.cast()),
        );
        let hwnd = match hwnd {
            Ok(value) => value,
            Err(error) => {
                drop(Box::from_raw(state_pointer));
                CoUninitialize();
                return Err(error);
            }
        };
        if let Some(icon) = icon {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
        // Retain native compositor shadow/rounded corners while the actual
        // titlebar and frame stay lightweight and fully custom drawn.
        let margins = MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corner).cast(),
            size_of_val(&corner) as u32,
        );
        if let Some(state) = state_mut(hwnd) {
            update_dwm_theme(hwnd, state.dark);
        }
        SetTimer(Some(hwnd), FILE_WATCH_TIMER, FILE_WATCH_INTERVAL_MS, None);
        SetTimer(
            Some(hwnd),
            BACKGROUND_LOAD_TIMER,
            BACKGROUND_LOAD_INTERVAL_MS,
            None,
        );
        let _ = ShowWindow(
            hwnd,
            if start_maximized {
                SW_SHOWMAXIMIZED
            } else {
                SW_SHOWNORMAL
            },
        );
        let _ = UpdateWindow(hwnd);
        windows::Win32::UI::Shell::DragAcceptFiles(hwnd, true);
        // File association metadata is refreshed after first paint so it never
        // delays opening a document. The EXE keeps icon resource 1; Markdown
        // documents use the separate document icon at resource index 1 (ID 2).
        if std::env::var_os("MARKDOWN_SKIP_REGISTRATION").is_none() {
            thread::spawn(register_markdown_file_icon);
        }

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let key = message.wParam.0 as u32;
            if let Some(s) = state_mut(hwnd) {
                if message.message == WM_KEYDOWN {
                    if s.desk.popup.is_some() {
                        s.menu_key(key);
                        continue;
                    }
                    if s.settings_open {
                        SendMessageW(hwnd, WM_KEYDOWN, Some(message.wParam), Some(message.lParam));
                        continue;
                    }
                    if key == 0x7a {
                        SendMessageW(hwnd, WM_KEYDOWN, Some(message.wParam), None);
                        continue;
                    }
                    if key == b'T' as u32
                        && GetKeyState(VK_CONTROL.0 as i32) < 0
                        && GetKeyState(VK_SHIFT.0 as i32) < 0
                        && GetKeyState(0x12) >= 0
                    {
                        if message.lParam.0 & (1 << 30) == 0 {
                            s.reopen_tab();
                        }
                        continue;
                    }
                    if key == 0x48 && GetKeyState(VK_CONTROL.0 as i32) < 0 {
                        if !s.settings_open {
                            SendMessageW(hwnd, WM_REPLACE, None, None);
                        }
                        continue;
                    }
                    if s.desk.replacing
                        && [s.desk.replacement, s.search_control].contains(&message.hwnd)
                        && !s.search_composing
                    {
                        if key == 9 {
                            let _ = SetFocus(Some(if message.hwnd == s.search_control {
                                s.desk.replacement
                            } else {
                                s.search_control
                            }));
                            continue;
                        }
                        if key == 13 && message.hwnd == s.desk.replacement {
                            s.replace_match(false);
                            continue;
                        }
                    }
                }
                if message.message == WM_LBUTTONDOWN
                    && s.desk.popup.is_some()
                    && message.hwnd != hwnd
                {
                    s.dismiss_menu();
                    continue;
                }
            }
            let search_has_focus = state_mut(hwnd).is_some_and(|state| {
                [state.search_control, state.desk.replacement].contains(&message.hwnd)
                    && state.search.open
            });
            if search_has_focus
                && message.message == WM_IME_STARTCOMPOSITION
                && let Some(state) = state_mut(hwnd)
            {
                state.search_composing = true;
            }
            if search_has_focus
                && message.message == WM_IME_ENDCOMPOSITION
                && let Some(state) = state_mut(hwnd)
            {
                state.search_composing = false;
            }
            let search_composing = state_mut(hwnd).is_some_and(|state| state.search_composing);
            if message.message == WM_KEYDOWN
                && key == 0x1B
                && let Some(state) = state_mut(hwnd)
                && state.editing
                && state.search.open
                && message.hwnd == state.edit_control
            {
                SendMessageW(hwnd, WM_CLOSE_SEARCH, None, None);
                continue;
            }
            if message.message == WM_LBUTTONDOWN
                && let Some(state) = state_mut(hwnd)
                && state.editing
                && state.search.open
                && message.hwnd == state.edit_control
            {
                // Close after dispatching the original click, so its coordinates
                // still refer to the editor's pre-close rectangle.
                let _ = PostMessageW(Some(hwnd), WM_CLOSE_SEARCH, WPARAM(0), LPARAM(0));
            }
            if message.message == WM_KEYDOWN
                && key == b'A' as u32
                && GetKeyState(VK_CONTROL.0 as i32) < 0
                && let Some(state) = state_mut(hwnd)
                && state.editing
                && message.hwnd == state.edit_control
            {
                SendMessageW(
                    state.edit_control,
                    EDIT_SET_SELECTION,
                    Some(WPARAM(0)),
                    Some(LPARAM(-1)),
                );
                continue;
            }
            if search_has_focus && !search_composing && message.message == WM_KEYDOWN && key == 0x0D
            {
                SendMessageW(
                    hwnd,
                    if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                        WM_SEARCH_PREVIOUS
                    } else {
                        WM_SEARCH_NEXT
                    },
                    Some(WPARAM(0)),
                    Some(LPARAM(0)),
                );
                continue;
            }
            if search_has_focus && message.message == WM_KEYDOWN && key == 0x1B {
                SendMessageW(hwnd, WM_CLOSE_SEARCH, Some(WPARAM(0)), Some(LPARAM(0)));
                continue;
            }
            if message.message == WM_MOUSEWHEEL
                && message.hwnd != hwnd
                && GetKeyState(VK_CONTROL.0 as i32) < 0
            {
                SendMessageW(
                    hwnd,
                    WM_MOUSEWHEEL,
                    Some(message.wParam),
                    Some(message.lParam),
                );
                continue;
            }
            if message.message == WM_KEYDOWN
                && GetKeyState(VK_CONTROL.0 as i32) < 0
                && (key == b'N' as u32
                    || key == b'E' as u32
                    || key == b'S' as u32
                    || key == b'L' as u32
                    || key == b'F' as u32)
            {
                let command = if key == b'N' as u32 {
                    WM_NEW_DOCUMENT
                } else if key == b'E' as u32 {
                    WM_TOGGLE_EDIT_MODE
                } else if key == b'S' as u32 {
                    if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                        WM_SAVE_AS
                    } else {
                        WM_SAVE_EDIT
                    }
                } else if key == b'F' as u32 {
                    WM_OPEN_SEARCH
                } else {
                    WM_TOGGLE_THEME
                };
                SendMessageW(hwnd, command, Some(WPARAM(0)), Some(LPARAM(0)));
                continue;
            }
            if message.message == WM_KEYDOWN
                && GetKeyState(VK_CONTROL.0 as i32) < 0
                && (key == b'Z' as u32 || key == b'Y' as u32)
                && let Some(state) = state_mut(hwnd)
                && state.editing
                && message.hwnd == state.edit_control
            {
                let redo = key == b'Y' as u32 || GetKeyState(VK_SHIFT.0 as i32) < 0;
                SendMessageW(state.edit_control, editor::STOP_GROUP_TYPING, None, None);
                SendMessageW(
                    state.edit_control,
                    if redo { editor::REDO } else { 0x00C7 },
                    None,
                    None,
                );
                // Native undo notifications are not sufficient to track the
                // saved-content marker consistently across Rich Edit versions.
                let _ = PostMessageW(Some(hwnd), WM_EDITOR_CHANGED, WPARAM(0), LPARAM(0));
                continue;
            }
            if message.message == WM_KEYDOWN
                && GetKeyState(VK_CONTROL.0 as i32) < 0
                && (key == b'O' as u32
                    || key == b'W' as u32
                    || key == b'0' as u32
                    || key == 0xBC
                    || key == VK_TAB.0 as u32)
                && message.hwnd != hwnd
            {
                SendMessageW(hwnd, WM_KEYDOWN, Some(message.wParam), Some(message.lParam));
                continue;
            }
            if message.message == WM_KEYDOWN
                && let Some(state) = state_mut(hwnd)
                && state.editing
                && message.hwnd == state.edit_control
            {
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(0x12) >= 0; // Alt
                if (ctrl && key == 0x56) || (key == 0x2D && GetKeyState(VK_SHIFT.0 as i32) < 0) {
                    // EM_PASTESPECIAL: only CF_UNICODETEXT, never paste HTML/RTF or objects.
                    SendMessageW(message.hwnd, 0x400 + 64, Some(WPARAM(13)), None);
                    continue;
                }
                let plain_enter = key == 13
                    && GetKeyState(VK_SHIFT.0 as i32) >= 0
                    && GetKeyState(VK_CONTROL.0 as i32) >= 0
                    && GetKeyState(0x12) >= 0;
                let operation = if plain_enter {
                    let draft = if state.editor_refresh_pending {
                        None
                    } else {
                        state
                            .documents
                            .get(state.active)
                            .and_then(|d| d.draft.as_deref())
                    };
                    Some(editor::continue_list(message.hwnd, draft))
                } else if ctrl && GetKeyState(VK_SHIFT.0 as i32) >= 0 {
                    match key {
                        0x42 => Some(crate::edits::Format::Bold),
                        0x49 => Some(crate::edits::Format::Italic),
                        0x4b => Some(crate::edits::Format::Link),
                        _ => None,
                    }
                    .map(|style| editor::format_selection(message.hwnd, style))
                } else {
                    None
                };
                if let Some(operation) = operation {
                    match operation {
                        Ok(true) if !state.editor_refresh_pending => {
                            state.editor_refresh_pending =
                                PostMessageW(Some(hwnd), WM_EDITOR_CHANGED, WPARAM(0), LPARAM(0))
                                    .is_ok();
                        }
                        Err(error) => state.show_toast(error),
                        Ok(false) if plain_enter => {
                            let _ = TranslateMessage(&message);
                            DispatchMessageW(&message);
                        }
                        _ => {}
                    }
                    continue;
                }
                if ctrl
                    && matches!(
                        key,
                        0x42 | 0x49 | 0x55 | 0x4A | 0x52 | 0xBB | 0x20 | 0xBE | 0xBC
                    )
                {
                    continue;
                }
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        CoUninitialize();
        Ok(())
    }
}
