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
nsh test --target macos   # light/dark screenshots into .nsh/out/
```

From the workspace root:

```sh
cargo test -p moncontrol-app   # headless flows, reminder/notification, and CLI installer tests (`tests/app.rs`)
```
