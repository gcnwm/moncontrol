# `moncontrol-app` Agent Guide

Read the root `AGENTS.md` first. This file covers desktop-app specifics for `crates/moncontrol-app`.

## Stack & Design System

- Rust NSH app (`nsh` CLI `0.12.0`, nsh crates `=0.12.0`, platform crates enable `features = ["svg"]`):
  a tray popup panel and a main window.
- Read the `nsh` and `nsh-design-guides` skills before changing UI,
  and keep `DESIGN.md` (tokens, states, motion inventory) current.
- Features compose `src/ui/` only; colors live only in `theme.json`.

## Architecture

- `moncontrol-app` has no direct `moncontrol-hid` dependency: it hosts `moncontrol-daemon`'s
  `DaemonHost` in-process (`device::DaemonBackend`) → `ModelId` planners → `Monitor::apply`.
- `moncontrol-daemon` owns the single dedicated HID worker thread (preserving macOS
  `IOHIDManager` run-loop affinity), the opt-in Panel Protect reminder state machine (off by
  default), and the owner-private local NDJSON IPC server so an optionally installed `moncontrol`
  CLI shares the monitor connection and pushes `DeviceUpdated` back to the UI.
- Never bypass planners or add raw-byte writes from the UI.
- `nsh.json` enables `singleInstance`; the bare binary also sets a stable app ID and forwards
  IPC v18 `Activate` before starting the platform (since v6 the canonical `srgb` mode key;
  legacy `hdr` is a load/CLI alias). `App()` claims endpoint ownership before any
  storage access, store startup, tray or window work. A secondary exits even if activation fails;
  only non-contention IPC I/O errors permit a daemon without IPC/reminder polling.
- Bare-binary demo launches bypass the ownership gate, use `dev.zois.moncontrol.demo` for both
  the root storage ID and platform app ID, and disable Linux/Windows single-instance forwarding.
  Non-demo launches keep `dev.zois.moncontrol` and single-instance enforcement.
- `MainPreview` and `TrayPanelPreview` stay ungated and omit app-launch CLI maintenance.

On macOS, `dock.rs` follows main window mount and cleanup. Visibility also changes on minimize and hide, so keep it separate from Dock policy.

## Commands & Verification

From `crates/moncontrol-app/`:

```sh
nsh check
nsh test --target macos --filter "page dashboard"   # one page's screenshots into .nsh/out/<config>/ (create the folders first)
nsh test --target macos   # every page and the gallery; only when a change reaches them all
```

Without the monitor, debug builds can run against a captured state, with no hardware involved:
`MONCONTROL_DEMO_SNAPSHOT=<repo>/research/snapshots/x24-presence-all-restored`, for
`nsh test --target macos`. Always set it: without it the test host is a normal launch, and if an
installed MonControl is running it activates that app and exits (every test fails with "the host
left"). For HDR use `MONCONTROL_DEMO_SNAPSHOT=<repo>/research/snapshots/x24-hdr-on
MONCONTROL_DEMO_HDR=1` (an SDR snapshot with HDR=1 disagrees, and every write refuses as HDR-unknown).
`MONCONTROL_DEMO_LATENCY_MS=<n>` makes the demo monitor's reads, writes and mode switches take n ms;
`MONCONTROL_DEMO_FAIL_WRITES=1` makes its writes and mode switches fail (after that latency), state
unchanged: both are for seeing the write feedback. Release builds ignore these variables.

Write-feedback screenshots: `MONCONTROL_DEMO_LATENCY_MS=3000 [MONCONTROL_DEMO_FAIL_WRITES=1] nsh test
--target macos --filter write-feedback` (pictures in `.nsh/out/write-feedback-<ok|failed>-<scheme>/`).
`nsh run` and bare `cargo run -p moncontrol-app` share storage with an installed MonControl
(`~/Library/Application Support/dev.zois.moncontrol/` on macOS) in non-demo mode, so they can change
the user's saved page, groups and profiles. Never run them in tests; use headless tests and `nsh test`.

## CLI install (`src/cli_install.rs`)

A managed `moncontrol` copy or link that differs from the bundled CLI reports `UpdateAvailable`
(Preferences shows Update, which runs the normal install, and Uninstall): after an app upgrade the IPC protocol
version of a stale copy no longer matches the daemon's, so it would be rejected. Primary
`store::start()` silently checks on a blocking task and refreshes only `UpdateAvailable` managed
copies (Windows `.exe` installs and non-symlink Unix copies) on release startup, logging
success/failure without a toast. It never installs `NotInstalled`, `Installed` or `Conflict`.
Unix symlinks already follow in-place app upgrades and are never silently repointed: if a different
app path runs (DMG, App Translocation, or worktree), the user must explicitly click Preferences
Update. Debug builds skip all automatic CLI mutation unless `set_installer` supplies an explicit
test override. Demo mode skips this maintenance; secondary instances exit before it. Preferences
still offers Update when an update is skipped or fails. Tests swap the installer with
`set_installer` and restore it with `clear_installer` in RAII guards.

Bundled discovery checks siblings, child `bin/` and `Helpers/`, then the macOS bundle's
`Contents/{Helpers,Resources}`; every candidate must differ from the app executable.
Windows packages place the CLI in `MonControl/bin/moncontrol.exe` (not alongside
`MonControl.exe`, which collides on NTFS). macOS packages use `Contents/Helpers/moncontrol`.
Unix normally installs a managed symlink. If the source is inside `APPDIR`, installation
instead makes a mode-0755 copy with length/hash metadata, so an AppImage unmount cannot
break it. Managed updates and copy/link migrations are atomic with metadata rollback;
modified or foreign copies/links are never overwritten or uninstalled. Old symlink
metadata remains readable.

## Packaging

From the repo root, `scripts/package.sh <macos|linux>` builds native-host release
packages with the bundled CLI. Windows uses native `scripts/package.ps1`, compatible
with Windows PowerShell 5.1 and PowerShell 7+; `scripts/package.sh windows` delegates
to it from Git Bash. `--dry-run` / `-DryRun` prints operations without building or installing.
The scripts run only the offline CLI help smoke test, never the GUI or hardware.
Default output is ignored `dist/` with `SHA256SUMS`:

- macOS DMG (`--format zip|both`), host architecture; ad-hoc signed unless
  `--sign-identity ID` is passed. `--notarize --notary-profile NAME` uses Keychain credentials.
- Windows Inno Setup 6 per-user installer plus portable ZIP (`-Format zip` for portable
  only), optional unchecked CLI PATH task, no UAC or MSIX. Signing uses
  `-SignIdentity SUBJECT` with signtool (`--format` / `--sign-identity` via Bash).
- Linux AppImage (`--format tarball` for AppDir), udev rule and instructions both bundled
  and emitted as sidecars. `AppRun --print-udev-rules` needs no GUI. Rules are never
  installed automatically. The default icon is `packaging/icon/app-icon-macos.png` on macOS
  and `packaging/icon/app-icon-square.png` on Windows and Linux; `--icon PATH` overrides it
  (PNG for all targets; SVG also accepted on Linux).

See root `AGENTS.md`, `scripts/package.sh --help` and `scripts/package.ps1 -Help`
for prerequisites and signing hooks.

## Updates (`src/updates.rs`)

- **When it checks:** on macOS and Windows, the primary instance (`updates::start()` from
  `App()`) runs a quiet `prompt_for_update` at launch, then a detached 15-minute interval runs
  another quiet check when `prefs.update_frequency` (Off / Daily / Weekly, default Daily) says
  one is due. "Check Now" (Preferences), and "Check for Updates…" in the app menu and the tray
  menu, report every outcome. Every check, launch, scheduled or manual, writes
  `prefs.update_last_checked_ms` from the store's clock (`Store::now_ms`); Preferences shows it
  as relative time. Changing the frequency or channel starts no check.
- **Never checks:** Linux, demo launches, previews, and the second instance, which exits before
  `App()` gets this far. Linux also hides Preferences' Updates section (`updates::supported()`).
- **Which feed:** chosen at run time: `prefs.update_channel` (Stable / Development), else the
  build's channel (`MONCONTROL_UPDATE_CHANNEL`, from `package.sh --channel dev`), via
  `updates::effective_channel`. A channel must be declared in `nsh.json`'s `updater.channels`.
  Switching back to Stable doesn't downgrade: the updater compares semver, so the next stable
  release is offered.
- **Features:** the platform crates need the `updater` feature, and Windows also `net`.
- **Development runs:** bare `cargo run` and `nsh run` have no packaged updater config, so the
  check finds nothing.

## Diagnostic report (`src/diagnostics.rs`)

Made only when the user asks (Preferences) and never sent by the app; "Open GitHub issue" opens the forms in
`.github/ISSUE_TEMPLATE/` with nothing in the URL. It reads the monitor through `DeviceBackend::probe` only. Anything
free-form added to it (log lines, error messages) must go through `Redactor`. `diagnostics::noted` wraps every setting
write and mode switch the store sends, and `noted_command` Panel Protect and reminder replies; a new write path needs one too.

## Layout (main window)

- The sidebar mirrors the monitor's OSD: Overview (panel care, status, the user's quick controls), then AI
  Navigator, Gaming Features, Modes, Input Source, PIP/PBP, OLED Care, General; Preferences (and the
  debug Components gallery) sit on the bottom bar. `src/osd.rs` places every catalogued setting
  (`GROUPS`, `DISCLOSURES`, `hidden_in_mode`), and its tests fail when a catalog id has no place.
- Pages are built from `src/ui/` pieces (`form_group`, `switch_disclosure`, `disclosure`,
  `color_field`, `tab_strip`, `number_field`, `menu`, `arranger`); `controls.rs` binds them to the store.
- `src/quick.rs` owns `prefs.quick_controls`: setting ids plus `@group:<n>` / `@separator:<n>` /
  `@spacer:<n>` tokens (smallest unused `n`); unknown tokens and ids the model lacks stay in place,
  unshown, so older versions (which skip non-catalog ids) still read the list. No migration.
- Unavailable settings are greyed with a reason; on the Modes page the per-mode ones are hidden
  instead. Writes work in HDR except the items `ModelId::refused_in_hdr` names (the OSD's
  HDR-disabled items and the picture settings GI's HDR path never sends, plus the custom RGB when the status
  disables it), greyed with "Not
  available while HDR is on."; there is no HDR banner. HDR Brightness sits under DisplayHDR on
  the Gaming page (`osd::HDR_DISCLOSURES`), present only while HDR is on and writable under EOTF Boost too.
  After a read-back mismatch, or when a write or switch leaves the monitor unreadable (it can re-enumerate on USB), the store runs one recovery schedule of reads only (at about 1, 3, 7 and 15 s) that keeps the last values, disables writes while the screen is stale, ends at the first good read and gives up with the normal failure.
- Mode tabs switch on click (arrow keys do nothing on purpose; the switch dialog is the one
  confirmation by default). `prefs.confirm_mode_switch` may skip only safe saved switches;
  non-Safe/unknown effects, offers and changed-plan retries always ask with Apply / Cancel.
  Every send still carries the dry-run plan's fingerprint and starting mode.

## Store rules (`src/store.rs`)

- `src/store/preferences.rs` owns `prefs_v1` and applies the language before saving an edit.
- `src/store/usage.rs` owns `usage_v1` by model. A stable read counts once per minute. Save every
  fifth tick with a known model, on acknowledged cleaning and on quit. Both modules return storage
  errors to the store, which shows the failure message.
- `src/store/reminders.rs` owns polling intent, pending IDs and in-flight replies. Store handles OS
  notifications and dialogs. Check the toggle generation after each asynchronous enable step.
- `src/store/reads.rs` handles visibility, probes, reads and bounded recovery. `src/store/writes.rs`
  owns monitor turns, optimistic tickets, channel ordering and mode-switch execution. The parent
  store presents confirmations and errors.
- Publish saved copies to the daemon on load and after successful persistence only. The worker
  selects the opened model’s copy inside the transaction for both preview and apply.
- `src/store/profiles.rs` owns profile migration, auto-backup, import, restore and sync status.
  An SDR backup needs both the independent HDR query and the status report to say SDR,
  including after a verified write. Keep the previous copy if either result is missing.
- `src/profile_store.rs` saves `mode_profiles_v1.json` atomically with `fsync`; inject `set_profile_store` for persistence tests.
- Writes go through `set_setting` / `set_settings` / `set_color` / `switch_mode` / `apply_offer`
  only; each plans, asks when there are effects, then sends with the reviewed plan's fingerprint
  (and, for switches and offers, the mode it started from) and verifies. The daemon re-plans in the
  write transaction and sends nothing if the plan differs (`PlanChanged` / `ModeChanged`); the
  store then asks again with the new change and effects. Every dialog body starts with the
  requested change. A switch's starting mode is captured when it is asked; a refusal for another
  mode (or a plan from one) ends the flow, forgets the displayed mode and requests a read, and
  mode-scoped writes wait for that read (they are dropped, not sent, without a known mode).
- The control shows the asked value at once (`shown_value`); a failed write returns the device
  value and puts the error on the row (the tray panel also gets a toast).
- A write asked during a read waits its turn; it is dropped if the displayed monitor or, for
  mode-scoped settings, the picture mode changed, and only the newest edit of a setting is sent.
- Auto-backup: each trusted SDR read saves the current mode's copy (`mode_sync` → Synced / Saved /
  Not saved). Imported or restored copies of the mode on screen are offered as an `ApplyOffer`,
  never stored silently; an offer applies in HDR too when the HDR reports agree (auto-backup stays SDR-only).
  The demo backend never saves profiles.

From the workspace root:

```sh
cargo test -p moncontrol-app   # headless flows, reminder/notification, and CLI installer tests (`tests/app.rs`)
```
