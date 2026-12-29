//! Both settings and documents stage complete files next to the destination.
//! Windows document writes use ReplaceFileW to retain destination metadata.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub fn stage(
    path: &Path,
    bytes: &[u8],
    install: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if path.file_name().is_none() {
        return Err(io::Error::other("无效的文件名"));
    }
    let (temporary, mut file) = loop {
        let temporary = path.with_file_name(format!(
            ".MarkDown-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        if temporary == path {
            continue;
        }
        match File::create_new(&temporary) {
            Ok(file) => break (temporary, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| install(&temporary));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

/// Compare after staging without allocating another full document.
pub fn disk_matches(path: &Path, baseline: &[u8]) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut buf = [0; 16 * 1024];
    for chunk in baseline.chunks(buf.len()) {
        if file.read_exact(&mut buf[..chunk.len()]).is_err() || &buf[..chunk.len()] != chunk {
            return false;
        }
    }
    matches!(file.read(&mut buf[..1]), Ok(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_install_preserves_target_and_removes_staged_file() {
        let dir = std::env::temp_dir().join(format!("markdown-stage-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("甲.md");
        let original = vec![42; 32769];
        fs::write(&path, &original).unwrap();
        let result = stage(&path, b"new", |temporary| {
            assert_eq!(fs::read(temporary)?, b"new");
            assert!(disk_matches(&path, &original));
            Err(io::Error::other("simulated replace failure"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        assert!(disk_matches(&path, &original));
        assert!(!disk_matches(&path, &original[..32768]));
        assert!(!disk_matches(&path, &[0; 32769]));
        assert!(!disk_matches(&path, &[42; 32770]));
        stage(&path, b"", |temp| fs::rename(temp, &path)).unwrap();
        assert!(disk_matches(&path, b""));
        fs::remove_file(&path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
