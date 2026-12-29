use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub block: usize,
    pub fraction: f32,
    pub at_end: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Typography {
    pub indent: bool,
    pub body: String,
    pub heading: String,
    pub editor: String,
    pub size: f32,
    pub edit_size: f32,
    pub edit_padding: f32,
    pub edit_leading: f32,
    pub tracking: f32,
    pub leading: f32,
    pub paragraph: f32,
    pub width: f32,
}
impl Default for Typography {
    fn default() -> Self {
        Self {
            body: "Microsoft YaHei UI".into(),
            indent: false,
            heading: String::new(),
            editor: "Cascadia Mono".into(),
            size: 21.25,
            edit_size: 20.,
            edit_padding: 32.,
            edit_leading: 1.35,
            tracking: 1.15,
            leading: 36. / 21.25,
            paragraph: 18.,
            width: 996.,
        }
    }
}
impl Typography {
    pub fn sanitize(&mut self) {
        self.size = self.size.clamp(12., 36.);
        self.edit_leading = (self.edit_leading.clamp(1., 2.) * 20.).round() / 20.;
        self.edit_padding = self.edit_padding.round().clamp(0., 80.);
        self.edit_size = self.edit_size.clamp(12., 36.);
        self.tracking = self.tracking.clamp(-0.5, 4.);
        self.leading = self.leading.clamp(1.2, 2.4);
        self.paragraph = self.paragraph.clamp(0., 36.);
        if self.width != 0. {
            self.width = self.width.clamp(560., 1400.);
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u8,
    pub dark: bool,
    pub restore_session: bool,
    pub remember_positions: bool,
    pub code_wrap: bool,
    pub show_outline: Option<bool>,
    pub tabs: Vec<String>,
    pub active_tab: usize,
    pub positions: HashMap<String, f32>,
    pub anchors: HashMap<String, Anchor>,
    pub typography: Typography,
    pub window_x: Option<i32>,
    pub window_y: Option<i32>,
    pub window_width: Option<i32>,
    pub window_height: Option<i32>,
    pub window_maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            dark: false,
            restore_session: false,
            remember_positions: true,
            code_wrap: false,
            show_outline: None,
            tabs: Vec::new(),
            active_tab: 0,
            positions: HashMap::new(),
            anchors: HashMap::new(),
            typography: Typography::default(),
            window_x: None,
            window_y: None,
            window_width: None,
            window_height: None,
            window_maximized: false,
        }
    }
}

impl Settings {
    pub fn remember_tabs<'a>(&mut self, paths: impl Iterator<Item = &'a Path>, active: usize) {
        self.tabs.clear();
        self.active_tab = 0;
        if !self.restore_session {
            return;
        }
        for (i, path) in paths.enumerate() {
            let Some(name) = path.to_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            if i <= active {
                self.active_tab = self.tabs.len();
            }
            self.tabs.push(name.to_owned());
        }
    }

    /// Keep the active file when earlier tabs disappear. If the active file
    /// itself is gone, prefer its previous neighbor, then the first survivor.
    pub fn open_tabs<T>(
        &self,
        arguments: Vec<PathBuf>,
        mut open: impl FnMut(PathBuf) -> Option<T>,
    ) -> (Vec<T>, usize) {
        let restoring = arguments.is_empty() && self.restore_session;
        let paths = if restoring {
            self.tabs.iter().map(PathBuf::from).collect()
        } else {
            arguments
        };
        let wanted = if restoring { self.active_tab } else { 0 };
        let mut known = HashMap::new();
        let mut tabs = Vec::new();
        let mut active = 0;
        for (i, path) in paths.into_iter().enumerate() {
            if path.as_os_str().is_empty() {
                continue;
            }
            let Ok(path) = std::path::absolute(path) else {
                continue;
            };
            let key = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            let index = if let Some(&index) = known.get(&key) {
                index
            } else {
                let Some(tab) = open(path) else { continue };
                let index = tabs.len();
                known.insert(key, index);
                tabs.push(tab);
                index
            };
            if i <= wanted {
                active = index;
            }
        }
        (tabs, active)
    }

    pub fn path_beside_executable() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("MarkDown.json")
    }

    pub fn load(path: &Path) -> Self {
        let mut settings: Self = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        settings.typography.sanitize();
        settings
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        crate::storage::stage(path, &bytes, |temporary| fs::rename(temporary, path))
    }

    pub fn position_for(&self, path: &Path) -> f32 {
        self.positions
            .get(&path.to_string_lossy().into_owned())
            .copied()
            .unwrap_or(0.0)
            .max(0.0)
    }
}

/// Session-only history. Never record discarded drafts or serialize these paths.
#[derive(Default)]
pub struct ClosedTabs(Vec<(PathBuf, usize)>);

impl ClosedTabs {
    pub fn remember(&mut self, path: &Path, index: usize) {
        if path.as_os_str().is_empty() {
            return;
        }
        self.forget(path);
        if self.0.len() == 16 {
            self.0.remove(0);
        }
        self.0.push((path.to_owned(), index));
    }

    pub fn forget(&mut self, path: &Path) {
        self.0.retain(|(p, _)| p != path);
    }

    pub fn available(&self) -> bool {
        !self.0.is_empty()
    }

    pub fn pop(&mut self) -> Option<(PathBuf, usize)> {
        self.0.pop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_malformed_files_use_safe_defaults() {
        let path = std::env::temp_dir().join("markdown-settings-missing-test.json");
        let settings = Settings::load(&path);
        assert!(settings.remember_positions);
        assert!(!settings.restore_session);
    }

    #[test]
    fn older_partial_json_receives_new_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"dark":true}"#).unwrap();
        assert!(settings.dark);
        assert!(settings.remember_positions);
        assert!(!settings.code_wrap);
    }

    #[test]
    fn restore_preserves_selection_across_unsaved_and_missing_tabs() {
        let mut s = Settings {
            restore_session: true,
            ..Default::default()
        };
        let paths = ["gone.md", "", "active.md", "other.md"];
        s.remember_tabs(paths.iter().map(Path::new), 2);
        assert_eq!(s.active_tab, 1);
        assert_eq!(s.tabs, ["gone.md", "active.md", "other.md"]);
        let (tabs, active) = s.open_tabs(vec![], |p| (!p.ends_with("gone.md")).then_some(p));
        assert_eq!(active, 0);
        assert!(tabs[active].ends_with("active.md"));
        s.remember_tabs(paths.iter().map(Path::new), 1);
        assert_eq!(s.active_tab, 0);
        s.restore_session = false;
        s.remember_tabs(paths.iter().map(Path::new), 2);
        assert!(s.tabs.is_empty());
        assert_eq!(s.active_tab, 0);
    }

    #[test]
    fn duplicate_launch_paths_are_opened_once_and_arguments_ignore_saved_index() {
        let s = Settings {
            restore_session: true,
            active_tab: 2,
            tabs: vec!["a.md".into(), "b.md".into(), "a.md".into()],
            ..Default::default()
        };
        let (restored, selected) = s.open_tabs(vec![], Some);
        assert_eq!(restored.len(), 2);
        assert_eq!(selected, 0);
        let (explicit, selected) = s.open_tabs(vec!["first.md".into(), "second.md".into()], Some);
        assert!(explicit.iter().all(|path| path.is_absolute()));
        assert!(explicit[selected].ends_with("first.md"));
        let (missing, selected) = s.open_tabs(Vec::new(), |_| None::<PathBuf>);
        assert!(missing.is_empty());
        assert_eq!(selected, 0);
    }

    #[test]
    fn settings_replace_round_trips_unicode_and_handles_corruption() {
        let path =
            std::env::temp_dir().join(format!("markdown-session-{}.json", std::process::id()));
        let mut s = Settings {
            restore_session: true,
            tabs: vec!["中文😀.md".into()],
            ..Default::default()
        };
        s.save(&path).unwrap();
        s.dark = true;
        s.save(&path).unwrap();
        let loaded = Settings::load(&path);
        assert!(loaded.dark && loaded.restore_session);
        assert_eq!(loaded.tabs, s.tabs);
        fs::write(&path, b"{").unwrap();
        assert!(!Settings::load(&path).restore_session);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn reopen_history_ignores_untitled_files_and_forgets_manual_opens() {
        let mut tabs = ClosedTabs::default();
        tabs.remember(Path::new(""), 0);
        assert!(!tabs.available());
        for i in 0..20 {
            tabs.remember(Path::new(&format!("{i}.md")), i);
        }
        assert_eq!(tabs.0.len(), 16);
        tabs.remember(Path::new("16.md"), 3);
        assert_eq!(tabs.pop(), Some(("16.md".into(), 3)));
        tabs.forget(Path::new("19.md"));
        assert_eq!(tabs.pop(), Some(("18.md".into(), 18)));
        assert!(!tabs.0.iter().any(|(p, _)| p == Path::new("16.md")));
    }
}
