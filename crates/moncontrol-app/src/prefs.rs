//! Preferences (`prefs_v1`), persisted through `nsh_core`'s app storage.

use serde::{Deserialize, Serialize};

pub const DEFAULT_QUICK_CONTROLS: &[&str] = &["brightness", "sdr_brightness_mode", "low_blue_light", "auto_dim", "static_screen_detection"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// `"system"`, `"zh"` or `"en"`.
    pub language: String,
    /// Setting ids shown in the tray panel, in order.
    pub quick_controls: Vec<String>,
    /// Setting groups the user collapsed (main window).
    pub collapsed_groups: Vec<String>,
    /// Main window page key.
    pub page: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            language: "system".into(),
            quick_controls: DEFAULT_QUICK_CONTROLS.iter().map(|s| s.to_string()).collect(),
            collapsed_groups: vec!["blocked".into(), "six_axis".into()],
            page: "dashboard".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_json_keeps_defaults() {
        let p: Prefs = serde_json::from_str(r#"{"language":"zh"}"#).unwrap();
        assert_eq!(p.language, "zh");
        assert_eq!(p.quick_controls, Prefs::default().quick_controls);
        assert_eq!(serde_json::from_str::<Prefs>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
    }

    #[test]
    fn legacy_json_ignores_removed_exposure_field() {
        let p: Prefs = serde_json::from_str(r#"{"language":"en","quick_controls":["brightness","low_blue_light"],"exposure_enabled":true}"#).unwrap();
        assert_eq!(p.language, "en");
        assert_eq!(p.quick_controls, vec!["brightness", "low_blue_light"]);
        assert_eq!(p.collapsed_groups, Prefs::default().collapsed_groups);
        assert_eq!(p.page, "dashboard");
    }
}
