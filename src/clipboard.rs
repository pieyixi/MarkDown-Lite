use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::core::{Error, Result};

const CF_UNICODE_TEXT: u32 = 13;

pub fn set_text(hwnd: HWND, value: &str) -> Result<()> {
    let encoded: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    unsafe {
        OpenClipboard(Some(hwnd))?;
        let operation = (|| {
            EmptyClipboard()?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, encoded.len() * size_of::<u16>())?;
            let pointer = GlobalLock(memory).cast::<u16>();
            if pointer.is_null() {
                return Err(Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(encoded.as_ptr(), pointer, encoded.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(CF_UNICODE_TEXT, Some(HANDLE(memory.0)))?;
            Ok(())
        })();
        let close = CloseClipboard();
        operation.and(close)
    }
}
