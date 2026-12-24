//! The diagnostic report (Preferences): plain English text for a public GitHub issue, made only
//! when the user asks and never sent by the app. The monitor is only read, through the same probe
//! as `moncontrol probe`. Serial numbers, the EDID, HID paths, the user name, the home folder and
//! saved profiles stay out: the probe never has them, and [`Redactor`] takes them out of the
//! app's log and of error messages.

use crate::device::{DeviceError, ExperimentalSet, WriteOutcome, backend};
use crate::store::store;
use crate::updates;
use moncontrol_daemon::{ProbeCandidate, ProbeReport};
use moncontrol_protocol::plan::Refusal;
use nsh_core::prelude::*;
use nsh_core::time::unix_ms;
use regex::Regex;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

/// The log's end, at most. With one monitor's probe (about 8 KB) the report stays well under
/// GitHub's 65,536 characters for an issue.
const LOG_BYTES: u64 = 20 * 1024;
const RECENT_WRITES: usize = 20;

// ---- Recent writes ------------------------------------------------------------------------

struct WriteRecord {
    at_ms: u64,
    what: String,
    outcome: String,
}

static WRITES: Mutex<VecDeque<WriteRecord>> = Mutex::new(VecDeque::new());

/// Passes on the outcome of a write (`what`), keeping it for the report. A failure also goes to
/// the log, which outlives the app. A plan that waits for the user's confirmation sent nothing
/// and is no outcome yet.
pub fn noted(what: String, result: Result<WriteOutcome, DeviceError>) -> Result<WriteOutcome, DeviceError> {
    let outcome = match &result {
        Err(DeviceError::Refused(Refusal::NeedsConfirmation { .. } | Refusal::PlanChanged { .. })) => return result,
        Ok(WriteOutcome::Applied(_)) => "read back as sent".to_owned(),
        Ok(WriteOutcome::NoChange(_)) => "nothing to change".to_owned(),
        Ok(WriteOutcome::Mismatch { offsets, .. }) => format!("read back differently at offsets {offsets:?}"),
        Err(DeviceError::Refused(r)) => format!("refused: {r}"),
        Err(e) => format!("failed: {}", describe(e)),
    };
    remember(what, outcome, !matches!(result, Ok(WriteOutcome::Applied(_) | WriteOutcome::NoChange(_))));
    result
}

/// [`noted`] for a command that has no read-back (Panel Protect and its reminder's replies);
/// `sent` says how it went.
pub fn noted_command<T>(
    what: String,
    result: Result<T, DeviceError>,
    sent: impl FnOnce(&T) -> &'static str,
) -> Result<T, DeviceError> {
    let outcome = match &result {
        Ok(answer) => sent(answer).to_owned(),
        Err(e) => format!("failed: {}", describe(e)),
    };
    remember(what, outcome, result.is_err());
    result
}

/// [`noted`] for an experimental write: what it read before and after, for whoever adds the model.
pub fn noted_experimental(
    id: &str,
    value: i32,
    mode: &str,
    result: Result<ExperimentalSet, DeviceError>,
) -> Result<ExperimentalSet, DeviceError> {
    let outcome = match &result {
        Ok(ExperimentalSet { write: w, .. }) => {
            let read_back = w.read_back.map_or_else(|| "nothing".to_owned(), |v| v.to_string());
            let sent = match (w.from == w.to, w.acknowledged) {
                (true, _) => "nothing to change",
                (_, true) => "acknowledged",
                (_, false) => "not acknowledged",
            };
            let verdict = if w.unexpected.is_empty() {
                "as expected".to_owned()
            } else {
                format!("NOT as expected: {}", w.unexpected.join(", "))
            };
            format!("was {}, {sent}, read back {read_back}, {verdict}", w.from)
        }
        Err(e @ DeviceError::Unverified(_)) => format!("sent, but not read back: {}", describe(e)),
        Err(e) => format!("not sent: {}", describe(e)),
    };
    let failed = !matches!(&result, Ok(s) if s.write.unexpected.is_empty());
    remember(format!("experimental: set {id} = {value} in mode {mode}"), outcome, failed);
    result
}

fn remember(what: String, outcome: String, failed: bool) {
    if failed {
        log::warn!("{what}: {outcome}");
    }
    let mut writes = WRITES.lock().unwrap_or_else(|p| p.into_inner());
    if writes.len() == RECENT_WRITES {
        writes.pop_front();
    }
    writes.push_back(WriteRecord { at_ms: unix_ms() as u64, what, outcome });
}

fn describe(e: &DeviceError) -> String {
    match e {
        DeviceError::NotFound => "no monitor found".into(),
        DeviceError::MultipleDevices(n) => format!("{n} monitors found"),
        DeviceError::Busy => "another program is using the monitor".into(),
        DeviceError::Timeout => "the monitor did not respond in time".into(),
        DeviceError::Unsupported => "not supported by this monitor".into(),
        DeviceError::StaleReminder => "the reminder is out of date".into(),
        DeviceError::InvalidReply(m) | DeviceError::Hid(m) | DeviceError::Unverified(m) => m.clone(),
        DeviceError::Refused(r) => r.to_string(),
    }
}

// ---- Redaction ----------------------------------------------------------------------------

/// Takes what identifies the user or their monitor out of free text.
struct Redactor(Vec<(Regex, &'static str)>);

impl Redactor {
    /// `secrets` are the monitor's known HID paths and serial numbers.
    fn new(home: Option<&str>, user: Option<&str>, secrets: &[String]) -> Self {
        let mut rules = Vec::new();
        let mut rule = |pattern: &str, with| match Regex::new(pattern) {
            Ok(re) => rules.push((re, with)),
            Err(e) => debug_assert!(false, "{pattern}: {e}"),
        };
        // HID paths by shape: macOS, Windows (also escaped by `{:?}`), Linux.
        rule(r#"DevSrvsID:\d+|IOService:[^\s"',)]+"#, "<hid path>");
        rule(r#"(?i)[/\\]{2,}[?.][/\\]+hid#[^\s"',)]+"#, "<hid path>");
        rule(r"/dev/hidraw\d+", "<hid path>");
        // After the shapes, which take a longer path that starts with a known one whole.
        for secret in secrets.iter().filter(|s| !s.is_empty()) {
            rule(&regex::escape(secret), "<removed>");
        }
        rule(r#"(?i)(\bserial(?:[ _]number)?["']?\s*[:=]\s*)(?:Some\()?(?:"[^"]*"|[^\s",)]+)\)?"#, "${1}<removed>");
        // The home folder, with either separator, single or escaped.
        let parts: Vec<String> =
            home.unwrap_or_default().split(['/', '\\']).filter(|p| !p.is_empty()).map(regex::escape).collect();
        if !parts.is_empty() {
            let drive = if home.is_some_and(|h| h.starts_with(['/', '\\'])) { r"[/\\]+" } else { "" };
            rule(&format!(r"(?i){drive}{}($|[^\w.-])", parts.join(r"[/\\]+")), "~${1}");
        }
        // Another account's home folder.
        rule(r#"(?i)([/\\](?:users|home)[/\\]+)[^/\\"'\r\n:]+"#, "${1}<user>");
        if let Some(user) = user.filter(|u| !u.is_empty()) {
            // A word of its own; a name in another script has no such edges and goes everywhere.
            let edge = |c: Option<char>| {
                if c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') { r"(?-u:\b)" } else { "" }
            };
            rule(
                &format!("(?i){}{}{}", edge(user.chars().next()), regex::escape(user), edge(user.chars().last())),
                "<user>",
            );
        }
        Self(rules)
    }

    fn for_this_user(secrets: &[String]) -> Self {
        let home = std::env::home_dir().map(|h| h.to_string_lossy().into_owned());
        let user = ["USER", "USERNAME", "LOGNAME"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
        Self::new(home.as_deref(), user.as_deref(), secrets)
    }

    fn clean(&self, text: &str) -> String {
        self.0.iter().fold(text.to_owned(), |text, (re, with)| re.replace_all(&text, *with).into_owned())
    }
}

// ---- What the report says -----------------------------------------------------------------

/// The app's own part, read from the store when the report is asked for.
struct AppFacts {
    version: String,
    channel: String,
    shown: String,
    error: Option<String>,
    /// The shown monitor's HID path and serial number, only to take them out.
    secrets: Vec<String>,
}

impl AppFacts {
    fn current() -> Self {
        let s = store();
        untracked(|| {
            let name = |c: Option<&'static str>| c.unwrap_or("stable");
            let build = name(updates::CHANNEL);
            let channel = match name(updates::effective_channel(s.prefs().update_channel, updates::CHANNEL)) {
                _ if !updates::supported() => format!("{build} (no self-update on this system)"),
                same if same == build => build.to_owned(),
                chosen => format!("{chosen} (this build: {build})"),
            };
            let shown = match (s.info(), s.current_key()) {
                (Some(info), key) => format!("{}, mode {}", info.name, key.map_or("unknown", |(_, mode)| mode)),
                (None, _) => "none".to_owned(),
            };
            let shown = if s.experimental_on() { format!("{shown}, experimental writes on") } else { shown };
            let target = s.displayed_target();
            Self {
                version: nsh_core::element::app_info()
                    .and_then(|i| i.version)
                    .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned()),
                channel,
                shown,
                error: s.error().map(|e| describe(&e)),
                secrets: target.into_iter().flat_map(|t| [Some(t.path), t.serial]).flatten().collect(),
            }
        })
    }
}

/// One monitor's probe, as far as it got, and why it ended early.
struct Probed {
    report: ProbeReport,
    error: Option<String>,
}

struct Monitors {
    probed: Result<Vec<Probed>, String>,
    /// Devices with a USB ID that other makers use too: listed, never read unasked.
    unread: Vec<ProbeCandidate>,
}

/// Make the report. `progress` gets how many commands were read and how many there are; the
/// probe stops when the task is dropped, between two batches.
pub async fn collect(progress: impl Fn(usize, usize)) -> String {
    let mut facts = AppFacts::current();
    let mut monitors = Monitors { probed: Ok(Vec::new()), unread: Vec::new() };
    match flat(blocking(|| backend().probe_candidates()).await) {
        Err(e) => monitors.probed = Err(e),
        Ok(candidates) => {
            facts.secrets.extend(candidates.iter().map(|c| c.path.clone()));
            let (msi, unread): (Vec<_>, Vec<_>) = candidates.into_iter().partition(|c| c.msi);
            monitors.unread = unread;
            let total = msi.len() * ProbeReport::total();
            let mut probed = Vec::new();
            for (n, candidate) in msi.into_iter().enumerate() {
                let mut report = ProbeReport::new(&candidate, true);
                let mut error = None;
                while let Some(ids) = report.next_batch() {
                    progress(n * ProbeReport::total() + report.done(), total);
                    let path = candidate.path.clone();
                    match flat(blocking(move || backend().probe(&path, &ids, true)).await) {
                        Ok(batch) => report.add(batch),
                        Err(e) => {
                            error = Some(e);
                            break;
                        }
                    }
                }
                probed.push(Probed { report, error });
            }
            monitors.probed = Ok(probed);
        }
    }
    let log = log_file();
    let finish = move || {
        let log = log_section(log.as_deref());
        let system = format!("{} ({})", os_name(), std::env::consts::ARCH);
        let mut writes = WRITES.lock().unwrap_or_else(|p| p.into_inner());
        let redactor = Redactor::for_this_user(&facts.secrets);
        render(&facts, &system, unix_ms() as u64, &monitors, writes.make_contiguous(), &log, &redactor)
    };
    blocking(finish).await.unwrap_or_else(|e| format!("MonControl couldn't make the report: {e}\n"))
}

fn flat<T, E: std::fmt::Display>(result: Result<Result<T, DeviceError>, E>) -> Result<T, String> {
    match result {
        Ok(result) => result.map_err(|e| describe(&e)),
        Err(e) => Err(e.to_string()),
    }
}

fn render(
    facts: &AppFacts,
    system: &str,
    now_ms: u64,
    monitors: &Monitors,
    writes: &[WriteRecord],
    log: &str,
    redactor: &Redactor,
) -> String {
    let mut out = String::from("MonControl diagnostic report\n");
    let _ = writeln!(out, "Created:      {}", utc(now_ms));
    let _ = writeln!(out, "Version:      {}", facts.version);
    let _ = writeln!(out, "Updates:      {}", facts.channel);
    let _ = writeln!(out, "System:       {system}");
    let _ = write!(out, "In the app:   {}", facts.shown);
    if let Some(e) = &facts.error {
        let _ = write!(out, " (last error: {})", redactor.clean(e));
    }
    out.push('\n');

    out.push_str("\n== Monitor ==\n");
    match &monitors.probed {
        Err(e) => {
            let _ = writeln!(out, "Couldn't look for monitors: {}", redactor.clean(e));
        }
        Ok(probed) if probed.is_empty() => out.push_str("No MSI monitor found.\n"),
        Ok(probed) => {
            for (i, p) in probed.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                out.push_str(&p.report.to_text());
                if let Some(e) = &p.error {
                    let _ = writeln!(out, "\nStopped early: {}", redactor.clean(e));
                }
            }
        }
    }
    for c in &monitors.unread {
        let _ = writeln!(
            out,
            "Not read: {:04X}:{:04X} interface {}, {} (may not be an MSI monitor; `moncontrol probe --device` reads it)",
            c.vendor_id,
            c.product_id,
            c.interface,
            c.product.as_deref().unwrap_or("unknown")
        );
    }

    out.push_str("\n== Recent changes ==\n");
    if writes.is_empty() {
        out.push_str("None since MonControl started.\n");
    }
    for w in writes {
        let _ = writeln!(out, "{}  {}: {}", utc(w.at_ms), w.what, redactor.clean(&w.outcome));
    }

    out.push_str("\n== App log ==\n");
    out.push_str(redactor.clean(log).trim_end());
    out.push('\n');
    out
}

/// The end of the app's log, or why there is none.
fn log_section(file: Option<&Path>) -> String {
    let Some(file) = file else { return "Not kept: this copy of MonControl isn't an installed package.".into() };
    match log_tail(file, LOG_BYTES) {
        Ok(log) if log.trim().is_empty() => "Empty.".into(),
        Ok(log) => log,
        Err(e) => format!("Couldn't be read: {e}"),
    }
}

/// The last whole lines of `file`, at most `max` bytes.
fn log_tail(file: &Path, max: u64) -> std::io::Result<String> {
    let mut f = std::fs::File::open(file)?;
    let start = f.metadata()?.len().saturating_sub(max);
    f.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    f.take(max).read_to_end(&mut bytes)?;
    if start > 0 {
        // The first line is probably cut, and half a path can't be recognized.
        let cut = bytes.iter().position(|b| *b == b'\n').map_or(bytes.len(), |i| i + 1);
        bytes.drain(..cut);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `2026-12-22T08:30:05Z`, as the log writes times.
fn utc(ms: u64) -> String {
    let (days, secs) = (ms / 86_400_000, ms / 1000 % 86_400);
    // Howard Hinnant's `civil_from_days`, for days since 1970.
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs / 60 % 60, secs % 60)
}

// ---- The system ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn os_name() -> String {
    static VERSION: LazyLock<Option<String>> = LazyLock::new(|| {
        let plist = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok()?;
        let after = plist.split_once("<key>ProductVersion</key>")?.1;
        Some(after.split_once("<string>")?.1.split_once("</string>")?.0.to_owned())
    });
    format!("macOS {}", VERSION.as_deref().unwrap_or("(unknown version)"))
}

#[cfg(target_os = "linux")]
fn os_name() -> String {
    static NAME: LazyLock<Option<String>> = LazyLock::new(|| {
        let release = std::fs::read_to_string("/etc/os-release").ok()?;
        Some(release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))?.trim_matches('"').to_owned())
    });
    format!("Linux, {}", NAME.as_deref().unwrap_or("unknown distribution"))
}

#[cfg(windows)]
fn os_name() -> String {
    static BUILD: LazyLock<Option<String>> = LazyLock::new(windows_build);
    format!("Windows, build {}", BUILD.as_deref().unwrap_or("unknown"))
}

/// Windows 10 and 11 differ only in the build number (11 starts at 22000).
#[cfg(windows)]
fn windows_build() -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (key, value) = (wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"), wide("CurrentBuildNumber"));
    let mut buf = [0u16; 32];
    let mut len = size_of_val(&buf) as u32;
    // SAFETY: nul-terminated names, and `len` is the buffer's size in bytes.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    let end = buf.iter().position(|&c| c == 0)?;
    (rc == ERROR_SUCCESS && end > 0).then(|| String::from_utf16_lossy(&buf[..end]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use moncontrol_daemon::{ProbeBatch, ProbeReply};
    use std::time::Duration;

    fn facts() -> AppFacts {
        AppFacts {
            version: "0.1.0-dev.812".into(),
            channel: "dev".into(),
            shown: "none".into(),
            error: Some("no monitor found".into()),
            secrets: Vec::new(),
        }
    }

    fn mac() -> Redactor {
        Redactor::new(Some("/Users/zara"), Some("zara"), &["DevSrvsID:42".into(), "CC2H123".into()])
    }

    fn text(monitors: &Monitors, writes: &[WriteRecord], log: &str) -> String {
        render(&facts(), "macOS 27.3 (aarch64)", 1_798_000_205_000, monitors, writes, log, &mac())
    }

    fn candidate(product_id: u16, msi: bool) -> ProbeCandidate {
        ProbeCandidate {
            path: "DevSrvsID:42".into(),
            product: Some("MSI Monitor".into()),
            vendor_id: 0x1462,
            product_id,
            interface: 0,
            msi,
        }
    }

    #[test]
    fn paths_names_and_serials_are_taken_out() {
        let mac = mac();
        for (from, to) in [
            ("aside at /Users/zara/Library/x.json: bad", "aside at ~/Library/x.json: bad"),
            ("home is /Users/zara", "home is ~"),
            ("ZARA logged in, bizzara did not", "<user> logged in, bizzara did not"),
            ("/Users/zarathustra/x", "/Users/<user>/x"),
            ("/home/other/x and \"/Users/Jo Doe/y\"", "/home/<user>/x and \"/Users/<user>/y\""),
            ("poll failed on DevSrvsID:42: gone", "poll failed on <hid path>: gone"),
            ("poll failed on DevSrvsID:4295112345: gone", "poll failed on <hid path>: gone"),
            ("open /dev/hidraw3 denied", "open <hid path> denied"),
            ("monitor CC2H123", "monitor <removed>"),
            ("serial: Some(\"AB 1\"), x", "serial: <removed>, x"),
            ("Serial number = 77, x", "Serial number = <removed>, x"),
        ] {
            assert_eq!(mac.clean(from), to);
        }
        let windows = Redactor::new(Some(r"C:\Users\Zara Doe"), Some("Zara Doe"), &[]);
        for (from, to) in [
            (r"at C:\Users\Zara Doe\AppData\x", r"at ~\AppData\x"),
            (r#""C:\\Users\\zara doe\\AppData""#, r#""~\\AppData""#),
            (r"on \\?\hid#vid_1462&pid_3fa4#7&1a2b&0#{4d1e55b2}: gone", r"on <hid path> gone"),
            (r#""\\\\?\\HID#VID_1462#7&1a""#, r#""<hid path>""#),
        ] {
            assert_eq!(windows.clean(from), to);
        }
        assert_eq!(
            Redactor::new(Some("/home/小明"), Some("小明"), &[]).clean("用户小明在/home/小明/x"),
            "用户<user>在~/x"
        );
        // Nothing known about the user: the shapes still go, the rest stays.
        assert_eq!(Redactor::new(None, Some(""), &[String::new()]).clean("a /dev/hidraw0 b"), "a <hid path> b");
    }

    #[test]
    fn a_report_has_everything_without_a_monitor() {
        let writes = [WriteRecord {
            at_ms: 1_798_000_000_000,
            what: "set gamma = 4".into(),
            outcome: "failed: /Users/zara/x".into(),
        }];
        let none = Monitors { probed: Ok(Vec::new()), unread: vec![candidate(0x5020, false)] };
        let out = text(&none, &writes, "2026-12-22T08:30:05.123Z WARN  a: /Users/zara/b\n");
        assert_eq!(
            out,
            "\
MonControl diagnostic report
Created:      2026-12-23T04:30:05Z
Version:      0.1.0-dev.812
Updates:      dev
System:       macOS 27.3 (aarch64)
In the app:   none (last error: no monitor found)

== Monitor ==
No MSI monitor found.
Not read: 1462:5020 interface 0, MSI Monitor (may not be an MSI monitor; `moncontrol probe --device` reads it)

== Recent changes ==
2026-12-23T04:26:40Z  set gamma = 4: failed: ~/x

== App log ==
2026-12-22T08:30:05.123Z WARN  a: ~/b
"
        );
        let failed = Monitors { probed: Err("open DevSrvsID:42".into()), unread: Vec::new() };
        let out = text(&failed, &[], "Empty.");
        assert!(out.contains("Couldn't look for monitors: open <hid path>\n"), "{out}");
        assert!(out.contains("None since MonControl started."), "{out}");
    }

    #[test]
    fn a_common_word_as_user_name_changes_only_free_text() {
        let facts = AppFacts { shown: "MSI MPG 322UR QD-OLED X24, mode user".into(), error: None, ..facts() };
        let writes = [WriteRecord { at_ms: 0, what: "switch to mode user".into(), outcome: "failed: user".into() }];
        let none = Monitors { probed: Ok(Vec::new()), unread: Vec::new() };
        let out = render(&facts, "Linux", 0, &none, &writes, "", &Redactor::new(Some("/home/user"), Some("user"), &[]));
        assert!(out.contains("X24, mode user\n") && out.contains("switch to mode user: failed: <user>"), "{out}");
    }

    #[test]
    fn a_probe_that_failed_midway_keeps_what_it_read() {
        let mut report = ProbeReport::new(&candidate(0x3FA4, true), true);
        let ids = report.next_batch().unwrap();
        let replies = ids.iter().map(|&id| ProbeReply { id, raw: b"malformed".to_vec() }).collect::<Vec<_>>();
        report.add(ProbeBatch {
            model_index: Some(112),
            uart_version: Some(21),
            replies,
            elapsed: Duration::from_millis(9),
        });
        let out = text(
            &Monitors {
                probed: Ok(vec![Probed { report, error: Some("gone: DevSrvsID:42".into()) }]),
                unread: Vec::new(),
            },
            &[],
            "",
        );
        for line in [
            "USB:          1462:3FA4 interface 0",
            "Model index:  112",
            "Supported:    no",
            "  1 GamingMode",
            "Stopped early: gone: <hid path>",
        ] {
            assert!(out.contains(line), "{line}: {out}");
        }
    }

    #[test]
    fn the_log_ends_whole() {
        let path = std::env::temp_dir().join(format!("moncontrol-log-tail-{}.log", std::process::id()));
        std::fs::write(&path, "first line\nsecond\nthird\n").unwrap();
        assert_eq!(log_tail(&path, 1000).unwrap(), "first line\nsecond\nthird\n");
        assert_eq!(log_tail(&path, 15).unwrap(), "second\nthird\n");
        assert_eq!(log_tail(&path, 3).unwrap(), "");
        std::fs::write(&path, "").unwrap();
        assert_eq!(log_section(Some(&path)), "Empty.");
        std::fs::remove_file(&path).unwrap();
        assert!(log_section(Some(&path)).starts_with("Couldn't be read"));
        assert!(log_section(None).starts_with("Not kept"));
    }

    #[test]
    fn times_are_utc() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(951_782_399_000), "2000-02-28T23:59:59Z");
        assert_eq!(utc(951_782_400_000), "2000-02-29T00:00:00Z");
        assert_eq!(utc(1_767_225_599_999), "2025-12-31T23:59:59Z");
    }

    #[test]
    fn the_system_is_known() {
        assert!(!os_name().contains("unknown"), "{}", os_name());
    }
}
