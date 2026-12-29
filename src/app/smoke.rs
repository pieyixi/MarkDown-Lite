//! Opt-in Windows desktop test. Run only the copied release executable,
//! isolated from the user's settings and normal single-instance window.
use super::*;
use std::process::Child;

struct Session {
    dir: PathBuf,
    app: Option<Child>,
}
impl Drop for Session {
    fn drop(&mut self) {
        if let Some(child) = self.app.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn message(hwnd: HWND, id: u32, w: usize, l: isize) -> usize {
    let mut result = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            id,
            WPARAM(w),
            LPARAM(l),
            SMTO_ABORTIFHUNG,
            5000,
            Some(&mut result),
        )
    };
    assert_ne!(sent.0, 0, "window message {id:#x} timed out");
    result
}

fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "window or file did not reach the expected state"
        );
        thread::sleep(Duration::from_millis(40));
    }
}

#[test]
#[ignore = "requires an interactive Windows desktop and a release build"]
fn release_window_round_trip() {
    let binary = std::env::var_os("MARKDOWN_SMOKE_EXE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/x86_64-pc-windows-gnu/release/MarkDown.exe")
        });
    let class = w!("MarkDown.Native.TestWindow");
    assert!(
        unsafe { FindWindowW(class, None) }.is_err(),
        "close other test instances first"
    );
    let dir = std::env::temp_dir().join(format!(
        "MarkDown 测试-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let mut session = Session {
        dir: dir.clone(),
        app: None,
    };
    let copy = dir.join("MarkDown.exe");
    fs::copy(binary, &copy).expect("build the Windows release binary first");
    let doc = dir.join("中文 文档.md");
    let paint = dir.join("paint.txt");
    fs::write(&doc, "\u{feff}# 标题\r\n\r\n原文 😀\r\n").unwrap();
    let child = Command::new(&copy)
        .current_dir(&dir)
        .arg(doc.file_name().unwrap())
        .env("MARKDOWN_SKIP_REGISTRATION", "1")
        .env("MARKDOWN_BENCH_OUTPUT", &paint)
        .spawn()
        .unwrap();
    let pid = child.id();
    session.app = Some(child);
    let hwnd = wait_for(|| {
        let window = unsafe { FindWindowW(class, None) }.ok()?;
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
        (owner == pid && fs::read_to_string(&paint).is_ok_and(|s| s.contains("first=")))
            .then_some(window)
    });
    message(hwnd, WM_TOGGLE_EDIT_MODE, 0, 0);
    let edit =
        wait_for(|| unsafe { FindWindowExW(Some(hwnd), None, w!("RICHEDIT50W"), None) }.ok());
    assert!(unsafe { IsWindowVisible(edit) }.as_bool());
    let mut buf = [0u16; 128];
    let n = message(edit, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize);
    assert_eq!(
        file_text::normalize(&String::from_utf16(&buf[..n]).unwrap()),
        "# 标题\n\n原文 😀\n"
    );
    let changed = wide("# 标题\r\n\r\n已保存 😀\r\n");
    assert_ne!(message(edit, WM_SETTEXT, 0, changed.as_ptr() as isize), 0);
    message(hwnd, WM_SAVE_EDIT, 0, 0);
    assert_eq!(
        fs::read(&doc).unwrap(),
        "\u{feff}# 标题\r\n\r\n已保存 😀\r\n".as_bytes()
    );
    message(hwnd, WM_TOGGLE_EDIT_MODE, 0, 0);
    assert!(!unsafe { IsWindowVisible(edit) }.as_bool());
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    assert!(wait_for(|| session.app.as_mut().unwrap().try_wait().unwrap()).success());
    assert!(dir.join("MarkDown.json").is_file());
}
