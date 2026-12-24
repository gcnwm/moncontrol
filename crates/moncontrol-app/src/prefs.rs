//! Preferences (`prefs_v1`), persisted through `nsh_core`'s app storage.

use serde::{Deserialize, Serialize};

pub const DEFAULT_QUICK_CONTROLS: &[&str] =
    &["brightness", "sdr_brightness_mode", "low_blue_light", "auto_dim", "static_screen_detection"];

/// Overview's quick controls until the user picks their own.
pub const DEFAULT_OVERVIEW_CONTROLS: &[&str] = &["brightness"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// `"system"`, `"zh"` or `"en"`.
    pub language: String,
    /// Ask before safe saved picture-mode switches; risky effects and offers always ask.
    pub confirm_mode_switch: bool,
    /// Setting ids shown in the tray panel, in order.
    pub quick_controls: Vec<String>,
    /// Setting ids (and `mode`) of Overview's quick controls, in order.
    pub overview_controls: Vec<String>,
    /// Disclosure groups the user collapsed (main window), by id.
    pub collapsed_groups: Vec<String>,
    /// Disclosure groups the user expanded, by id: with `collapsed_groups` it records the user's
    /// choice whichever way a group starts ([`Prefs::group_open`]).
    pub expanded_groups: Vec<String>,
    /// Main window page key.
    pub page: String,
    /// Opt-in Panel Protect reminder polling & OS notification delivery (off by default).
    pub panel_reminders: bool,
    /// Keep running (in the tray) after the main window closes; `None` follows the platform
    /// default ([`keep_running_default`]).
    pub keep_running: Option<bool>,
    /// How often the app checks for updates on its own (macOS and Windows).
    pub update_frequency: UpdateFrequency,
    /// The update feed the user chose; `None` follows the build's channel.
    #[serde(deserialize_with = "tolerant_channel")]
    pub update_channel: Option<UpdateChannel>,
    /// When the last update check started (Unix ms), whoever started it.
    pub update_last_checked_ms: Option<u64>,
    /// Keys of the read-only models the user turned experimental writes on for. Stable builds
    /// ignore it.
    pub experimental_models: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateFrequency {
    Off,
    #[default]
    Daily,
    Weekly,
}

/// A value this version doesn't know (a later version's) is the default, so it never drops the
/// rest of the preferences.
impl<'de> Deserialize<'de> for UpdateFrequency {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "off" => Self::Off,
            "weekly" => Self::Weekly,
            _ => Self::Daily,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    Dev,
}

/// A channel this version doesn't know (a later version's) follows the build's channel, so it
/// never drops the rest of the preferences.
fn tolerant_channel<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<UpdateChannel>, D::Error> {
    Ok(match Option::<String>::deserialize(deserializer)?.as_deref() {
        Some("stable") => Some(UpdateChannel::Stable),
        Some("dev") => Some(UpdateChannel::Dev),
        _ => None,
    })
}

/// Whether the app keeps running in the tray once its window closes, unless the user chose:
/// macOS and Windows always have a menu bar / notification area; a Linux desktop may have no
/// tray, so there the window is the app.
pub fn keep_running_default(os: nsh_core::platform::Os) -> bool {
    !matches!(os, nsh_core::platform::Os::Linux)
}

/// What a launch does: open the main window (first launch, or when the window is the app), and
/// whether closing it quits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchPolicy {
    pub show_window: bool,
    pub quit_on_close: bool,
}

pub fn launch_policy(first_launch: bool, keep_running: bool) -> LaunchPolicy {
    LaunchPolicy { show_window: first_launch || !keep_running, quit_on_close: !keep_running }
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            language: "system".into(),
            confirm_mode_switch: true,
            quick_controls: DEFAULT_QUICK_CONTROLS.iter().map(|s| s.to_string()).collect(),
            overview_controls: DEFAULT_OVERVIEW_CONTROLS.iter().map(|s| s.to_string()).collect(),
            collapsed_groups: Vec::new(),
            expanded_groups: Vec::new(),
            page: "dashboard".into(),
            panel_reminders: false,
            keep_running: None,
            update_frequency: UpdateFrequency::default(),
            update_channel: None,
            update_last_checked_ms: None,
            experimental_models: Vec::new(),
        }
    }
}

impl Prefs {
    /// Whether disclosure group `id` is open: the user's last choice, else `default_open`.
    pub fn group_open(&self, id: &str, default_open: bool) -> bool {
        if self.collapsed_groups.iter().any(|g| g == id) {
            false
        } else if self.expanded_groups.iter().any(|g| g == id) {
            true
        } else {
            default_open
        }
    }

    /// Records the user opening or closing disclosure group `id`.
    pub fn set_group_open(&mut self, id: &str, open: bool) {
        self.collapsed_groups.retain(|g| g != id);
        self.expanded_groups.retain(|g| g != id);
        let list = if open { &mut self.expanded_groups } else { &mut self.collapsed_groups };
        list.push(id.to_string());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn disclosure_state_follows_the_user_whichever_way_it_starts() {
        let mut p = Prefs::default();
        assert!(!p.group_open("six_axis", false));
        assert!(p.group_open("other", true));
        p.set_group_open("six_axis", true);
        p.set_group_open("other", false);
        assert!(p.group_open("six_axis", false));
        assert!(!p.group_open("other", true));
        p.set_group_open("six_axis", false);
        assert!(!p.group_open("six_axis", false));
        assert_eq!(p.collapsed_groups, vec!["other", "six_axis"]);
        assert!(p.expanded_groups.is_empty());
        let back: Prefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back, p);
    }

    use super::*;

    #[test]
    fn overview_and_the_tray_keep_separate_lists() {
        let p: Prefs = serde_json::from_str(r#"{"quick_controls":["gamma"]}"#).unwrap();
        assert_eq!(p.overview_controls, DEFAULT_OVERVIEW_CONTROLS, "preferences saved before Overview had a list");
        let p: Prefs = serde_json::from_str(r#"{"overview_controls":[]}"#).unwrap();
        assert!(p.overview_controls.is_empty(), "an emptied list stays empty");
        assert_eq!(p.quick_controls, DEFAULT_QUICK_CONTROLS);
    }

    #[test]
    fn mode_switch_confirmation_defaults_true_and_false_roundtrips() {
        assert!(Prefs::default().confirm_mode_switch);
        assert!(serde_json::from_str::<Prefs>(r#"{"language":"en"}"#).unwrap().confirm_mode_switch);
        let p = Prefs { confirm_mode_switch: false, ..Prefs::default() };
        assert_eq!(serde_json::from_str::<Prefs>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
    }

    #[test]
    fn partial_json_keeps_defaults() {
        let p: Prefs = serde_json::from_str(r#"{"language":"zh"}"#).unwrap();
        assert_eq!(p.language, "zh");
        assert!(!p.panel_reminders);
        assert_eq!(p.quick_controls, Prefs::default().quick_controls);
        assert_eq!(serde_json::from_str::<Prefs>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
    }

    #[test]
    fn legacy_json_ignores_removed_exposure_field() {
        let p: Prefs = serde_json::from_str(
            r#"{"language":"en","quick_controls":["brightness","low_blue_light"],"exposure_enabled":true}"#,
        )
        .unwrap();
        assert_eq!(p.language, "en");
        assert_eq!(p.quick_controls, vec!["brightness", "low_blue_light"]);
        assert_eq!(p.collapsed_groups, Prefs::default().collapsed_groups);
        assert_eq!(p.page, "dashboard");
        assert!(!p.panel_reminders);
    }

    #[test]
    fn structural_quick_control_tokens_round_trip_with_their_collapse_state() {
        let json = r#"{"quick_controls":["@group:1","brightness","@separator:2","@spacer:1","@later:1","other_model_id"],"collapsed_groups":["@group:1"]}"#;
        let p: Prefs = serde_json::from_str(json).unwrap();
        assert_eq!(
            p.quick_controls,
            vec!["@group:1", "brightness", "@separator:2", "@spacer:1", "@later:1", "other_model_id"]
        );
        assert!(!p.group_open("@group:1", true));
        assert_eq!(serde_json::from_str::<Prefs>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
    }

    #[test]
    fn linux_without_a_chosen_background_opens_its_window_and_quits_on_close() {
        use nsh_core::platform::Os;
        assert!(keep_running_default(Os::MacOs));
        assert!(keep_running_default(Os::Windows));
        assert!(!keep_running_default(Os::Linux));
        // A tray-less Linux desktop never starts with no reachable window.
        assert_eq!(
            launch_policy(false, keep_running_default(Os::Linux)),
            LaunchPolicy { show_window: true, quit_on_close: true }
        );
        // macOS / Windows start in the tray after the first launch and keep running.
        assert_eq!(launch_policy(false, true), LaunchPolicy { show_window: false, quit_on_close: false });
        assert_eq!(launch_policy(true, true), LaunchPolicy { show_window: true, quit_on_close: false });
        let p: Prefs = serde_json::from_str(r#"{"keep_running":true}"#).unwrap();
        assert_eq!(p.keep_running, Some(true));
        assert_eq!(Prefs::default().keep_running, None);
    }

    #[test]
    fn update_prefs_default_to_daily_on_the_build_channel_and_round_trip() {
        let p = Prefs::default();
        assert_eq!(
            (p.update_frequency, p.update_channel, p.update_last_checked_ms),
            (UpdateFrequency::Daily, None, None)
        );
        let old: Prefs = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert_eq!(
            (old.update_frequency, old.update_channel, old.update_last_checked_ms),
            (UpdateFrequency::Daily, None, None)
        );
        let p = Prefs {
            update_frequency: UpdateFrequency::Weekly,
            update_channel: Some(UpdateChannel::Dev),
            update_last_checked_ms: Some(1_700_000_000_000),
            ..Prefs::default()
        };
        let json = serde_json::to_value(&p).unwrap();
        assert_eq!(
            (&json["update_frequency"], &json["update_channel"]),
            (&serde_json::json!("weekly"), &serde_json::json!("dev"))
        );
        assert_eq!(serde_json::from_value::<Prefs>(json).unwrap(), p);
        for (text, want) in
            [("off", UpdateFrequency::Off), ("daily", UpdateFrequency::Daily), ("weekly", UpdateFrequency::Weekly)]
        {
            assert_eq!(serde_json::from_value::<UpdateFrequency>(serde_json::json!(text)).unwrap(), want);
        }
        assert_eq!(
            serde_json::from_str::<Prefs>(r#"{"update_channel":"stable"}"#).unwrap().update_channel,
            Some(UpdateChannel::Stable)
        );
    }

    #[test]
    fn an_unknown_update_frequency_is_daily_and_keeps_the_other_prefs() {
        let p: Prefs = serde_json::from_str(
            r#"{"language":"zh","update_frequency":"hourly","update_channel":"dev","confirm_mode_switch":false}"#,
        )
        .unwrap();
        assert_eq!(p.update_frequency, UpdateFrequency::Daily);
        assert_eq!(p.language, "zh");
        assert_eq!(p.update_channel, Some(UpdateChannel::Dev));
        assert!(!p.confirm_mode_switch);
    }

    #[test]
    fn an_unknown_update_channel_follows_the_build_and_keeps_the_other_prefs() {
        let p: Prefs = serde_json::from_str(r#"{"language":"zh","update_channel":"beta","quick_controls":["brightness"],"confirm_mode_switch":false,"update_frequency":"weekly"}"#).unwrap();
        assert_eq!(p.update_channel, None);
        assert_eq!(p.language, "zh");
        assert_eq!(p.quick_controls, vec!["brightness"]);
        assert!(!p.confirm_mode_switch);
        assert_eq!(p.update_frequency, UpdateFrequency::Weekly);
        assert_eq!(serde_json::from_str::<Prefs>(r#"{"update_channel":null}"#).unwrap().update_channel, None);
        assert_eq!(
            serde_json::from_str::<Prefs>(r#"{"update_channel":"dev"}"#).unwrap().update_channel,
            Some(UpdateChannel::Dev)
        );
    }

    #[test]
    fn panel_reminders_persists_when_enabled() {
        let mut p = Prefs::default();
        assert!(!p.panel_reminders);
        p.panel_reminders = true;
        let roundtrip: Prefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert!(roundtrip.panel_reminders);
    }
}
