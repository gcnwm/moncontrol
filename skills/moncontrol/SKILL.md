---
name: moncontrol
description: Read, inspect, preview, and safely change supported MSI monitor settings (brightness, contrast, gamma, color, OLED Care, picture modes) via the `moncontrol` CLI. Use whenever the user asks about monitor state, OSD settings, dry-run/previewing a monitor change, or applying a monitor setting or picture mode.
---

# `moncontrol` CLI Workflow

Always pass `--json` to `moncontrol` commands so both successes and errors emit strictly one JSON object on stdout.

Device commands require the MonControl app. If the CLI reports `app_not_running`, open MonControl or restart it if it is already running. On Linux, closing the main window quits the app by default. Enable the preference to keep it running after the window closes to continue using the CLI. Only help works offline. `settings` requires the app. Update a manually installed CLI alongside the app. By default `mode` uses the app’s saved profile for the connected model. On `no_saved_profile`, report the available `saved_modes` and stop. The app parses the contents of `--gi` files (2 MiB encoded request limit).

## 1. Discovery & Device Selection

1. Discover connected monitors before running device commands:
   ```sh
   moncontrol list --json
   ```
   - Empty `devices: []` → inform the user no supported MSI monitor is connected.
   - Exactly 1 device → `--device <path>` is optional, though passing it explicitly is safe.
   - More than 1 device → **ALWAYS** pass `--device <path>` on `show`, `get`, `dump`, `probe`, `set`, and `mode`. If it is ambiguous which monitor the user meant, stop and ask the user to pick from `devices` (never guess; omitting `--device` fails with exit `2` and `error.kind == "multiple_devices"`).

2. Inspect setting IDs, legal `domain` values, `risk` tiers (`safe`, `side_effects`, `blocked`), `ui_offset`, and `notes` through the app without accessing hardware:
   ```sh
   moncontrol settings --model mpg322ur_qd_oled_x24 --json
   ```
   (Use the `model_key` returned by `moncontrol list --json`, or omit `--model` for the default model.)

## 2. Protocol Units vs. UI Display Values

- `get` and `show` report both:
  - `value`: the **protocol unit** passed to `moncontrol set <id> <value>`.
  - `ui_value`: the value displayed in the monitor OSD / MSI UI (`ui_value = value + ui_offset`).
- OLED Care reducing levels (for example `static_screen_level`) and `corner_uniformity` have `ui_offset = 1`: UI levels are 1-based while protocol values are 0-based.
- Always check `domain` and `ui_offset` in `settings --json` before calling `set`, and translate UI levels to protocol units (`value = ui_value - ui_offset`).

## 3. Read-Only & Preview Workflow (Zero Writes)

- Read a single setting:
  ```sh
  moncontrol get brightness --json
  ```
- Read full snapshot (current picture mode, HDR state, and all settings):
  ```sh
  moncontrol show --json
  ```
- Report a monitor MonControl doesn't support yet (`error.kind` is `model_mismatch` with a message that says so), for a GitHub issue. It only reads, takes up to a minute, and leaves out serial numbers (pass `--fast` to skip the 100 ms per-read pause, or `--json` for structured output):
  ```sh
  moncontrol probe
  ```
- Preview a change without writing anything to hardware (**"preview" means omit `--apply` — no monitor settings are changed**):
  ```sh
  moncontrol set gamma 4 --json
  ```
  - On exit `0`, check `result`:
    - `"dry_run"`: shows `plan.effects` and `plan.wire_changes` with **0 HID writes**.
    - `"no_change"`: device is already at the target value (`wire_changes` is empty).

Never include `--apply` when reading or previewing settings.

## 4. Confirmation & Safety Boundaries

- **Never add `--apply`** unless the user explicitly asked to apply a change to the monitor.
- **Never confirm automatically.** If `set` or `mode` exits with code `3` and `error.refusal.code == "needs_confirmation"`, read `error.change` (the requested change: `{kind: "setting", id, from, to}` or `{kind: "mode", from, to}`) and `error.effects`, display the change and every side effect (`<id>: <from> -> <to>`) to the user, and ask for explicit confirmation. Only then re-run with `--confirm-plan <error.fingerprint> --from-mode <error.from_mode> --apply` (`--apply` only if the user asked to apply; `--from-mode` is required for `mode`). `--confirm` only previews the plan in a dry run (it prints the exact re-run command); `--confirm --apply` without `--confirm-plan` is refused (`unreviewed_confirm`, nothing sent): never use it.
- **`plan_changed`:** if a `--confirm-plan` run exits `3` with `error.refusal.code == "plan_changed"`, the monitor changed since the plan was reviewed and **nothing was sent**. Show the NEW `error.change` and `error.effects`, ask the user again, and re-run with the new `error.fingerprint` and `error.from_mode`.
- **`mode_changed`, `starting_mode_unknown`, `unreviewed_confirm`:** the picture mode changed since review, the monitor's picture mode is not recognized (or the review did not name it), or a bare `--confirm` was used to apply. Nothing was sent; report it and stop.
- **Never bypass safety refusals** (`hdr_unknown`, `not_available_in_hdr`, `mode_not_available_in_hdr`, `blocked`, `not_available`, `protected_field_touched`, `preliminary_write_required`, `out_of_domain`, `mode_unavailable`, `wrong_model`). Report the refusal reason to the user and stop.
- **Read-only models:** `moncontrol list --json`, `show`, `get`, and `dump` work on every supported model, but all except the MPG 322UR QD-OLED X24 are read-only: every `set` and `mode` is refused with `read_only_model` and nothing is planned or sent. Report it and stop; there is no way around it. Some of them report settings one at a time: a setting with `available: false` got no answer, so don't quote its value, and an unknown HDR state or picture mode is unknown, not off.
- **HDR:** writes work while HDR is on, except the items the monitor's OSD disables in HDR (refused as `not_available_in_hdr`: brightness, contrast, color temperature, low blue light, saturation, six-axis, gamma, AI features, Optix Scope, SDR Brightness, PIP/PBP) and the sRGB (`srgb`, legacy alias `hdr`), Black-White (`black_white`), Adobe RGB (`adobe_rgb`) and Display P3 (`display_p3`) picture modes (`mode_not_available_in_hdr`). Those four modes are switchable in SDR when status allows. `hdr_unknown` means the HDR state could not be confirmed: nothing was planned.
- **Never invoke Panel Protect maintenance or raw HID byte commands.** Blocked settings (`input_source`, `type_c_pd_charge`, `kvm_upstream`, `pbp`, `presence_sensing`, `adaptive_dim`, `mode` via single-byte `set`) are read-only; picture mode changes must go through `moncontrol mode <mode> [--gi <file>]` with explicit user confirmation. A mode switch applies only that mode's picture settings (brightness, contrast, sharpness, image enhancement, color temperature and its RGB, low blue light, saturation, six-axis, gamma); other settings stay as the monitor has them.

## 5. Exit Codes & Verification Mismatches

| Exit Code | Meaning | Action |
| --- | --- | --- |
| `0` | Success (`read`, `dry_run`, `no_change`, or `--apply` `verified`) | Report result to the user. |
| `1` | Device, HID, daemon/IPC, file I/O, or GI export error (`not_found`, `busy`, `timeout`, `bad_response`, `model_mismatch`, `app_not_running`, `unsupported_request` (update the app), `unsupported`, `hid_error`, `codec_error`, `daemon_version_mismatch`, `daemon_error`, `stale_reminder`, `invalid_reminder_reply`, `io_error`, `invalid_gi_export`) | Report `error.kind` and `error.message`; on `daemon_version_mismatch`, tell the user to reinstall/update the CLI from MonControl Preferences; on `app_not_running`, ask the user to open or restart MonControl; if `daemon_error` occurs because the IPC connection dropped during `--apply`, monitor state is uncertain so run `moncontrol show` before doing anything else; never assume a write succeeded or resend blindly. |
| `2` | Usage error, unknown model/mode/setting (`usage`, `unknown_model`, `unknown_mode`, `unknown_setting`), `missing_mode`, `wrong_model` (GI export mismatch), or `multiple_devices` | Fix command arguments or ask user which `--device` path to use. |
| `3` | Protocol safety refusal (`error.kind == "refusal"`) | For `needs_confirmation`, present `error.change` and `error.effects` and ask the user before re-running with `--confirm-plan <error.fingerprint> --from-mode <error.from_mode> --apply`. For `plan_changed`, nothing was sent: show the new `error.change` and `error.effects` and ask again. For `mode_changed`, `starting_mode_unknown`, `unreviewed_confirm` and other refusals, report and stop. |
| `4` | Write sent over HID, post-write verification failed (`result == "unverified"`): `unknown`, `unverifiable`, post-write value mismatch (`error.kind == "verification_mismatch"`, `mismatched` non-empty) or post-write read-back failure (`error.kind == "verification_read_failed"`, `mismatched == []`) | **STOP immediately. Do NOT resend.** Report `error.kind`, `error.message`, any `mismatched` payload offsets, and `plan` details to the user. |
