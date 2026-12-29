//! Lazy, plain-text Windows Rich Edit sessions. A session belongs to one tab,
//! so hiding it never destroys its selection, scroll position or undo queue.
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    MOVE_FILE_FLAGS, MoveFileExW, REPLACE_FILE_FLAGS, ReplaceFileW,
};
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows::core::PCWSTR;

pub const SET_TEXT_MODE: u32 = 0x400 + 89;

use windows::Win32::UI::Controls::RichEdit::{ITextDocument, tomResume, tomSuspend};
use windows::core::{IUnknown, Interface};

// Keep display-only formatting out of the document's undo/redo stack.
pub struct FormatGuard(ITextDocument);
impl FormatGuard {
    pub fn begin(hwnd: HWND) -> Option<Self> {
        let mut ole: Option<IUnknown> = None;
        unsafe {
            SendMessageW(
                hwnd,
                0x400 + 60,
                None,
                Some(LPARAM(std::ptr::addr_of_mut!(ole) as isize)),
            );
            let doc = ole?.cast::<ITextDocument>().ok()?;
            doc.Undo(tomSuspend.0).ok()?;
            Some(Self(doc))
        }
    }
}
impl Drop for FormatGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Undo(tomResume.0);
        }
    }
}
pub const SET_UNDO_LIMIT: u32 = 0x400 + 82;
pub const REDO: u32 = 0x400 + 84;
pub const STOP_GROUP_TYPING: u32 = 0x400 + 88;
pub const SET_EVENT_MASK: u32 = 0x400 + 69;
pub const GET_TEXT: u32 = 0x400 + 94;
pub const FIND_TEXT: u32 = 0x400 + 124;
pub const SET_SELECTION: u32 = 0x400 + 55;

#[repr(C)]
struct GetText {
    bytes: u32,
    flags: u32,
    codepage: u32,
    default_char: *const u8,
    used_default: *mut i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Range {
    pub start: i32,
    pub end: i32,
}

#[repr(C)]
struct FindText {
    search: Range,
    text: *const u16,
    found: Range,
}

pub unsafe fn units(hwnd: HWND) -> Result<Vec<u16>, &'static str> {
    // WM_GETTEXTLENGTH may overestimate Rich Edit's internal CR-only text;
    // over-allocation is safe. GETTEXTEX preserves the native find coordinates.
    let length = usize::try_from(unsafe { SendMessageW(hwnd, 0x000E, None, None) }.0)
        .map_err(|_| "无法读取编辑器长度")?;
    if length >= (u32::MAX / 2) as usize {
        return Err("文档过大");
    }
    let mut buffer = vec![0_u16; length + 1];
    let options = GetText {
        bytes: (buffer.len() * 2) as u32,
        flags: 0,
        codepage: 1200,
        default_char: std::ptr::null(),
        used_default: std::ptr::null_mut(),
    };
    let count = unsafe {
        SendMessageW(
            hwnd,
            GET_TEXT,
            Some(WPARAM(&options as *const _ as usize)),
            Some(LPARAM(buffer.as_mut_ptr() as isize)),
        )
    }
    .0;
    if count < 0 || count as usize > length || (count == 0 && length > 0) {
        return Err("无法完整读取编辑器内容");
    }
    buffer.truncate(count as usize);
    Ok(buffer)
}

pub unsafe fn text(hwnd: HWND) -> Result<String, &'static str> {
    let buffer = unsafe { units(hwnd)? };
    String::from_utf16(&buffer).map_err(|_| "编辑器中有不完整的字符，请完成输入后重试")
}

pub unsafe fn selection(hwnd: HWND) -> Range {
    let mut selected = Range::default();
    unsafe {
        SendMessageW(
            hwnd,
            0x400 + 52,
            None,
            Some(LPARAM(&mut selected as *mut _ as isize)),
        )
    };
    selected
}

pub unsafe fn format_selection(
    hwnd: HWND,
    style: crate::edits::Format,
) -> Result<bool, &'static str> {
    let selected = unsafe { selection(hwnd) };
    let content = unsafe { units(hwnd)? };
    let start = selected.start as usize;
    let end = (selected.end as usize).min(content.len());
    let Some(edit) = crate::edits::format(&content, start..end, style) else {
        return Ok(false);
    };
    unsafe { apply_edit(hwnd, content.len(), edit) }
}

pub unsafe fn continue_list(hwnd: HWND, draft: Option<&str>) -> Result<bool, &'static str> {
    use windows::Win32::UI::Input::Ime::{
        GCS_COMPSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext,
    };
    let ime = unsafe { ImmGetContext(hwnd) };
    if !ime.is_invalid() {
        let composing = unsafe { ImmGetCompositionStringW(ime, GCS_COMPSTR, None, 0) };
        let _ = unsafe { ImmReleaseContext(hwnd, ime) };
        if composing > 0 {
            return Ok(false);
        }
    }
    let r = unsafe { selection(hwnd) };
    if r.start != r.end || r.start < 0 {
        return Ok(false);
    }
    let current;
    let source = if let Some(text) = draft {
        text
    } else {
        current = crate::file_text::normalize(&unsafe { text(hwnd)? });
        &current
    };
    let Some(edit) = crate::edits::list_enter(source, r.start as usize) else {
        return Ok(false);
    };
    // When removing an empty marker, verify the native selection still
    // addresses the same source that was used to plan the deletion.
    if !edit.replace.is_empty()
        && draft.is_some()
        && crate::file_text::normalize(&unsafe { text(hwnd)? }) != source
    {
        return Ok(false);
    }
    unsafe { apply_edit(hwnd, source.encode_utf16().count(), edit) }
}

unsafe fn apply_edit(
    hwnd: HWND,
    content_len: usize,
    mut edit: crate::edits::Edit,
) -> Result<bool, &'static str> {
    if content_len - edit.replace.len() + edit.text.len() > i32::MAX as usize {
        return Err("文档过大");
    }
    edit.text.push(0);
    unsafe {
        SendMessageW(hwnd, STOP_GROUP_TYPING, None, None);
        select(
            hwnd,
            Range {
                start: edit.replace.start as i32,
                end: edit.replace.end as i32,
            },
        );
        SendMessageW(
            hwnd,
            0xc2,
            Some(WPARAM(1)),
            Some(LPARAM(edit.text.as_ptr() as isize)),
        );
        SendMessageW(hwnd, STOP_GROUP_TYPING, None, None);
        select(
            hwnd,
            Range {
                start: edit.select.start as i32,
                end: edit.select.end as i32,
            },
        );
    }
    Ok(true)
}

pub unsafe fn find_all(hwnd: HWND, query: &str) -> Vec<Range> {
    if query.is_empty() {
        return Vec::new();
    }
    let query: Vec<u16> = query.encode_utf16().chain(Some(0)).collect();
    let mut request = FindText {
        search: Range { start: 0, end: -1 },
        text: query.as_ptr(),
        found: Range::default(),
    };
    let mut matches = Vec::new();
    loop {
        let found = unsafe {
            SendMessageW(
                hwnd,
                FIND_TEXT,
                Some(WPARAM(1)),
                Some(LPARAM(&mut request as *mut _ as isize)),
            )
        }
        .0;
        if found < 0 || request.found.end <= request.search.start {
            break;
        }
        matches.push(request.found);
        request.search.start = request.found.end;
    }
    matches
}

pub unsafe fn select(hwnd: HWND, range: Range) {
    unsafe {
        SendMessageW(
            hwnd,
            SET_SELECTION,
            None,
            Some(LPARAM(&range as *const _ as isize)),
        );
        SendMessageW(hwnd, 0x00B7, None, None); // EM_SCROLLCARET
    }
}

/// A unique sibling is written and flushed before the atomic Windows replace.
/// `expected` also detects another writer while the temporary file is prepared.
pub fn write_atomic(path: &Path, bytes: &[u8], expected: Option<&[u8]>) -> Result<(), String> {
    crate::storage::stage(path, bytes, |temporary| {
        if let Some(baseline) = expected {
            if !crate::storage::disk_matches(path, baseline) {
                return Err(io::Error::other(
                    "文件在保存过程中被其他程序修改，请重新保存或另存为",
                ));
            }
        } else if path.try_exists()? {
            return Err(io::Error::other("目标文件已出现，请重新确认另存为"));
        }
        let target: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let temp: Vec<u16> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            if expected.is_some() {
                ReplaceFileW(
                    PCWSTR(target.as_ptr()),
                    PCWSTR(temp.as_ptr()),
                    PCWSTR::null(),
                    REPLACE_FILE_FLAGS(0),
                    None,
                    None,
                )
            } else {
                MoveFileExW(
                    PCWSTR(temp.as_ptr()),
                    PCWSTR(target.as_ptr()),
                    MOVE_FILE_FLAGS(0),
                )
            }
        }
        .map_err(|e| io::Error::other(e.to_string()))
    })
    .map_err(|e| e.to_string())
}

const _: () = assert!(size_of::<Range>() == 8);

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn native_text_round_trip_and_undo() {
        use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::w;
        unsafe {
            LoadLibraryExW(w!("Msftedit.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).unwrap();
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("RICHEDIT50W"),
                w!(""),
                WINDOW_STYLE(ES_MULTILINE as u32),
                0,
                0,
                500,
                500,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            SendMessageW(window, SET_TEXT_MODE, Some(WPARAM(2 | 8 | 32)), None);
            let source = "# Alpha\n\nfirst alpha 😀 中文\nlast alpha\n";
            let display: Vec<u16> = source
                .replace('\n', "\r\n")
                .encode_utf16()
                .chain(Some(0))
                .collect();
            SetWindowTextW(window, PCWSTR(display.as_ptr())).unwrap();
            assert_eq!(crate::file_text::normalize(&text(window).unwrap()), source);
            SendMessageW(window, 0x00B1, Some(WPARAM(usize::MAX)), Some(LPARAM(-1)));
            SendMessageW(window, STOP_GROUP_TYPING, None, None);
            SendMessageW(
                window,
                0x00C2,
                Some(WPARAM(1)),
                Some(LPARAM(w!(" ONE").as_ptr() as isize)),
            );
            assert_eq!(
                crate::file_text::normalize(&text(window).unwrap()),
                format!("{source} ONE")
            );
            SendMessageW(window, 0x00C7, None, None);
            assert_eq!(crate::file_text::normalize(&text(window).unwrap()), source);
            select(window, Range { start: 2, end: 7 });
            assert!(format_selection(window, crate::edits::Format::Bold).unwrap());
            assert_eq!(
                crate::file_text::normalize(&text(window).unwrap()),
                source.replacen("Alpha", "**Alpha**", 1)
            );
            SendMessageW(window, 0x00C7, None, None);
            assert_eq!(crate::file_text::normalize(&text(window).unwrap()), source);
            let list = w!("- [x] 已完成");
            SetWindowTextW(window, list).unwrap();
            select(window, Range { start: 9, end: 9 });
            assert!(continue_list(window, Some("- [x] 已完成")).unwrap());
            assert_eq!(text(window).unwrap(), "- [x] 已完成\r- [ ] ");
            SendMessageW(window, 0xc7, None, None);
            assert_eq!(text(window).unwrap(), "- [x] 已完成");
            DestroyWindow(window).unwrap();
        }
    }
    #[test]
    fn atomic_save_detects_conflicts_and_creates_new_files() {
        let directory =
            std::env::temp_dir().join(format!("markdown-editor-test-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("save.md");
        if path.exists() {
            fs::remove_file(&path).unwrap();
        }
        write_atomic(&path, b"original", None).unwrap();
        assert!(write_atomic(&path, b"bad", None).is_err());
        assert!(write_atomic(&path, b"bad", Some(b"stale")).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        write_atomic(&path, b"saved", Some(b"original")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"saved");
        fs::remove_file(path).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
