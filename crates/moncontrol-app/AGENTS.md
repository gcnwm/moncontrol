# `moncontrol-app` Agent Guide

Read the root `AGENTS.md` first. This file covers desktop-app specifics for `crates/moncontrol-app`.

## Stack & Design System

- Rust NSH app (`nsh` CLI `0.7.2`, nsh crates `=0.7.2`, platform crates enable `features = ["svg"]`):
  a tray popup panel and a main window.
- Read the `nsh` and `nsh-design-guides` / `gpui-kit-design-guides` skills before changing UI,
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

## Commands & Verification

From `crates/moncontrol-app/`:

```sh
nsh check
nsh run
nsh test --target macos   # screenshot matrix into .nsh/out/<config>/ (create the folders first)
```

Without the monitor, debug builds can run against a captured state, with no hardware involved:
`MONCONTROL_DEMO_SNAPSHOT=<repo>/research/snapshots/x24-presence-all-restored` (add
`MONCONTROL_DEMO_HDR=1` for HDR on), for `nsh run` and `nsh test --target macos`.
`MONCONTROL_DEMO_LATENCY_MS=<n>` makes the demo monitor's reads, writes and mode switches take n ms;
`MONCONTROL_DEMO_FAIL_WRITES=1` makes its writes and mode switches fail (after that latency), state
unchanged: both are for seeing the write feedback. Release builds ignore these variables.

The main window mirrors the monitor's OSD menus: `src/osd.rs` places every catalogued setting, and
its tests fail when a catalog id has no place.

From the workspace root:

```sh
cargo test -p moncontrol-app   # headless flows, reminder/notification, and CLI installer tests (`tests/app.rs`)
```
