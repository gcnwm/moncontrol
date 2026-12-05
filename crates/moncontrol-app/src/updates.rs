//! Self-update through NSH's updater, on macOS and Windows packages. A dev package
//! (`MONCONTROL_UPDATE_CHANNEL=dev` at build time) checks only the `dev` channel of `nsh.json`'s
//! `updater`; every other build checks the stable releases. Linux packages never update themselves.

use nsh_core::prelude::*;
use nsh_core::runtime::{prompt_for_update, UpdatePromptOptions};

/// The `nsh.json` update channel this build follows; `None` is the stable releases.
pub const CHANNEL: Option<&str> = channel(option_env!("MONCONTROL_UPDATE_CHANNEL"));

const fn channel(value: Option<&'static str>) -> Option<&'static str> {
    match value {
        Some(name) if !name.is_empty() => Some(name),
        _ => None,
    }
}

/// Whether this platform's packages update themselves.
pub const fn supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "windows"))
}

fn options() -> UpdatePromptOptions {
    let options = UpdatePromptOptions::default();
    match CHANNEL {
        Some(name) => options.channel(name),
        None => options,
    }
}

/// Runs the prompt outside the caller's owner: a menu's effect re-runs when the language changes,
/// which would end a task it owns.
fn prompt(options: UpdatePromptOptions) {
    Owner::detached().run(move || spawn(prompt_for_update(options)));
}

/// The check at launch: shows nothing unless there is an update the user hasn't skipped.
pub fn check_in_background() {
    if supported() && !crate::device::is_demo_mode() {
        prompt(options().quiet(true));
    }
}

/// "Check for Updates…": reports every outcome, including "up to date" and failures.
pub fn check_now() {
    if supported() {
        prompt(options());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_channel_is_the_stable_releases() {
        assert_eq!(channel(None), None);
        assert_eq!(channel(Some("")), None);
        assert_eq!(channel(Some("dev")), Some("dev"));
    }

    #[test]
    fn the_dev_channel_is_declared_in_nsh_json() {
        let nsh: serde_json::Value = serde_json::from_str(include_str!("../nsh.json")).unwrap();
        let updater = &nsh["updater"];
        assert_eq!(updater["github"], "gcnwm/moncontrol");
        assert!(updater["publicKey"].as_str().is_some_and(|key| !key.is_empty()), "unsigned manifests must be refused");
        assert_eq!(updater["channels"]["dev"], "https://github.com/gcnwm/moncontrol/releases/download/dev/latest.json");
        if let Some(name) = CHANNEL {
            assert!(updater["channels"][name].is_string(), "channel {name} is not declared in nsh.json");
        }
    }
}
