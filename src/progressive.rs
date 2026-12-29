//! Pick jobs from the live tab list so closing an unstarted tab cancels it.
//! A completed result occupies its slot until the UI takes it from the channel.
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    time::SystemTime,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Load {
    Complete,
    Waiting,
    Running(u64),
    Failed,
}

impl Load {
    pub fn pending(self) -> bool {
        matches!(self, Self::Waiting | Self::Running(_))
    }
}

pub fn next<T>(
    tabs: &[T],
    active: usize,
    running: usize,
    pending: impl Fn(&T) -> bool,
) -> Option<usize> {
    if running >= 2 {
        None
    } else if tabs.get(active).is_some_and(&pending) {
        Some(active)
    } else {
        tabs.iter().position(pending)
    }
}

/// Do not attach the timestamp of a later version to older parsed bytes.
pub fn read(path: &Path, expected: Option<SystemTime>) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let before = file.metadata()?;
    if before.modified().ok() != expected {
        return Err(io::Error::other("文件在预览后已更改"));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    if after.modified().ok() != expected
        || before.len() != after.len()
        || after.len() != bytes.len() as u64
    {
        return Err(io::Error::other("文件在读取期间已更改"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_concurrency_prioritizes_active_and_skips_closed_or_running_tabs() {
        let mut waiting = vec![true, true, false, true];
        assert_eq!(next(&waiting, 3, 0, |&p| p), Some(3));
        waiting[3] = false;
        assert_eq!(next(&waiting, 3, 1, |&p| p), Some(0));
        waiting[0] = false;
        assert_eq!(next(&waiting, 1, 2, |&p| p), None);
        waiting.remove(1);
        assert_eq!(next(&waiting, 1, 1, |&p| p), None);
        assert_eq!(next::<bool>(&[], 0, 0, |&p| p), None);
    }

    #[test]
    fn only_pending_loads_can_defer_navigation() {
        assert!(Load::Waiting.pending());
        assert!(Load::Running(7).pending());
        assert_ne!(Load::Running(7), Load::Running(8));
        assert!(!Load::Complete.pending());
        assert!(!Load::Failed.pending());
    }

    #[test]
    fn second_pass_only_accepts_the_preview_version() {
        let path = std::env::temp_dir().join(format!("markdown-pass-{}.md", std::process::id()));
        std::fs::write(&path, "# 分段加载").unwrap();
        let stamp = path.metadata().unwrap().modified().unwrap();
        assert_eq!(
            read(&path, Some(stamp)).unwrap(),
            std::fs::read(&path).unwrap()
        );
        assert!(read(&path, Some(stamp + std::time::Duration::from_secs(10))).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
