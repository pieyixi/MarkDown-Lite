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
        fs::write(path, bytes)
    }

    pub fn position_for(&self, path: &Path) -> f32 {
        self.positions
            .get(&path.to_string_lossy().into_owned())
            .copied()
            .unwrap_or(0.0)
            .max(0.0)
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
}
