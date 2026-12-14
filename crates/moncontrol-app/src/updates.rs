//! Self-update through NSH's updater, on macOS and Windows packages. The app checks at launch
//! and then on the user's schedule (`prefs.update_frequency`), and on "Check Now" / "Check for
//! Updates…". It follows the channel the user picked in Preferences (`prefs.update_channel`), else
//! the build's: a dev package (`MONCONTROL_UPDATE_CHANNEL=dev` at build time) checks the `dev`
//! channel of `nsh.json`'s `updater`, every other build the stable releases. Linux packages never
//! update themselves.

use crate::i18n::{fmt, Key, Lang};
use crate::prefs::{UpdateChannel, UpdateFrequency};
use crate::store::store;
use nsh_core::prelude::*;
use nsh_core::runtime::{prompt_for_update, UpdatePromptOptions};
use std::time::Duration;

/// The `nsh.json` update channel this build follows; `None` is the stable releases.
pub const CHANNEL: Option<&str> = channel(option_env!("MONCONTROL_UPDATE_CHANNEL"));

/// How often the schedule asks whether a check is due.
const SCHEDULE_EVERY: Duration = Duration::from_secs(15 * 60);

const MINUTE_MS: u64 = 60 * 1000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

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

/// The `nsh.json` channel to check: the user's choice, else the build's (`None` is the stable
/// releases).
pub fn effective_channel(pref: Option<UpdateChannel>, build: Option<&'static str>) -> Option<&'static str> {
    match pref {
        Some(UpdateChannel::Stable) => None,
        Some(UpdateChannel::Dev) => Some("dev"),
        None => build,
    }
}

/// Whether the schedule checks now: never when off, at once when no check was recorded or the
/// clock went back past the last one, else once its period has passed.
pub fn due(frequency: UpdateFrequency, last: Option<u64>, now: u64) -> bool {
    let period = match frequency {
        UpdateFrequency::Off => return false,
        UpdateFrequency::Daily => DAY_MS,
        UpdateFrequency::Weekly => 7 * DAY_MS,
    };
    match last {
        None => true,
        Some(last) if last > now => true,
        Some(last) => now - last >= period,
    }
}

/// Preferences' "Last checked …" line: when the last check was, relative to `now`.
pub fn last_checked_text(last: Option<u64>, now: u64, lang: Lang) -> String {
    let Some(last) = last else { return fmt(Key::NeverChecked, lang, &[]) };
    let elapsed = now.saturating_sub(last);
    let when = if elapsed < MINUTE_MS {
        fmt(Key::JustNow, lang, &[])
    } else if elapsed < HOUR_MS {
        fmt(Key::MinutesAgo, lang, &[("n", &(elapsed / MINUTE_MS).to_string())])
    } else if elapsed < DAY_MS {
        fmt(Key::HoursAgo, lang, &[("n", &(elapsed / HOUR_MS).to_string())])
    } else {
        fmt(Key::DaysAgo, lang, &[("n", &(elapsed / DAY_MS).to_string())])
    };
    fmt(Key::LastChecked, lang, &[("when", &when)])
}

fn options() -> UpdatePromptOptions {
    let options = UpdatePromptOptions::default();
    match effective_channel(untracked(|| store().prefs().update_channel), CHANNEL) {
        Some(name) => options.channel(name),
        None => options,
    }
}

/// Records the check's time in the preferences, then runs the prompt outside the caller's owner:
/// a menu's effect re-runs when the language changes, which would end a task it owns.
fn check(options: UpdatePromptOptions) {
    let s = store();
    let now = untracked(|| s.now_ms());
    s.update_prefs(|p| p.update_last_checked_ms = Some(now));
    Owner::detached().run(move || spawn(prompt_for_update(options)));
}

/// The primary app's checks: one at launch, then whenever the schedule is due. Each shows nothing
/// unless there is an update the user hasn't skipped.
pub fn start() {
    if !supported() || crate::device::is_demo_mode() {
        return;
    }
    check(options().quiet(true));
    // Owned by no component, so it runs for the app's lifetime.
    Owner::detached().run(|| {
        set_interval(SCHEDULE_EVERY, || {
            let s = store();
            let (prefs, now) = untracked(|| (s.prefs(), s.now_ms()));
            if due(prefs.update_frequency, prefs.update_last_checked_ms, now) {
                check(options().quiet(true));
            }
        })
    });
}

/// "Check Now" / "Check for Updates…": reports every outcome, including "up to date" and failures.
pub fn check_now() {
    if supported() {
        check(options());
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
    fn updates_are_supported_only_on_macos_and_windows() {
        assert_eq!(supported(), cfg!(any(target_os = "macos", target_os = "windows")));
        if cfg!(target_os = "linux") {
            assert!(!supported(), "Linux hides the Updates section and never checks");
        }
    }

    #[test]
    fn the_users_channel_wins_over_the_builds() {
        for build in [None, Some("dev")] {
            assert_eq!(effective_channel(Some(UpdateChannel::Stable), build), None);
            assert_eq!(effective_channel(Some(UpdateChannel::Dev), build), Some("dev"));
            assert_eq!(effective_channel(None, build), build);
        }
    }

    #[test]
    fn a_check_is_due_after_its_period_and_never_when_off() {
        let now = 1_700_000_000_000;
        for last in [None, Some(0), Some(now - 8 * DAY_MS), Some(now + 1)] {
            assert!(!due(UpdateFrequency::Off, last, now));
        }
        for freq in [UpdateFrequency::Daily, UpdateFrequency::Weekly] {
            assert!(due(freq, None, now), "never checked");
            assert!(due(freq, Some(now + MINUTE_MS), now), "the clock went back");
        }
        assert!(!due(UpdateFrequency::Daily, Some(now - DAY_MS + 1), now));
        assert!(due(UpdateFrequency::Daily, Some(now - DAY_MS), now));
        assert!(!due(UpdateFrequency::Weekly, Some(now - 7 * DAY_MS + 1), now));
        assert!(!due(UpdateFrequency::Weekly, Some(now - DAY_MS), now));
        assert!(due(UpdateFrequency::Weekly, Some(now - 7 * DAY_MS), now));
    }

    #[test]
    fn last_checked_reads_as_relative_time() {
        let now = 1_700_000_000_000;
        let en = |last| last_checked_text(last, now, Lang::En);
        assert_eq!(en(None), "Not checked yet");
        assert_eq!(en(Some(now)), "Last checked just now");
        assert_eq!(en(Some(now + HOUR_MS)), "Last checked just now", "a clock that went back");
        assert_eq!(en(Some(now - MINUTE_MS + 1)), "Last checked just now");
        assert_eq!(en(Some(now - MINUTE_MS)), "Last checked 1 min ago");
        assert_eq!(en(Some(now - HOUR_MS + 1)), "Last checked 59 min ago");
        assert_eq!(en(Some(now - HOUR_MS)), "Last checked 1 h ago");
        assert_eq!(en(Some(now - DAY_MS + 1)), "Last checked 23 h ago");
        assert_eq!(en(Some(now - DAY_MS)), "Last checked 1 d ago");
        assert_eq!(en(Some(now - 9 * DAY_MS)), "Last checked 9 d ago");
        let zh = |last| last_checked_text(last, now, Lang::Zh);
        assert_eq!(zh(None), "尚未检查");
        assert_eq!(zh(Some(now)), "上次检查：刚刚");
        assert_eq!(zh(Some(now - 5 * MINUTE_MS)), "上次检查：5 分钟前");
        assert_eq!(zh(Some(now - 2 * HOUR_MS)), "上次检查：2 小时前");
        assert_eq!(zh(Some(now - 3 * DAY_MS)), "上次检查：3 天前");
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
