# `moncontrol` CLI Reference

[简体中文](cli.zh-CN.md)

`moncontrol` is the command-line tool for reading, previewing, and safely changing supported MSI monitor settings. Writes default to dry-run; `--apply` is required to send changes over HID.

Install it from the desktop app via **Preferences → Command-line tool (moncontrol)**, or build it from source (`cargo build --release -p moncontrol-cli`).

## Commands and Flags

```sh
moncontrol list [--json]
moncontrol settings [--model <key>] [--json]
moncontrol show [--device <path>] [--json]
moncontrol get <id> [--device <path>] [--json]
moncontrol dump [--device <path>] [--json]
moncontrol probe [--device <path>] [--fast] [--json]
moncontrol set <id> <value> [--device <path>] [--confirm | --confirm-plan <fingerprint> [--from-mode <mode>]] [--apply] [--json]
moncontrol mode <mode> [--gi <file>] [--device <path>] [--confirm | --confirm-plan <fingerprint> --from-mode <mode>] [--apply] [--json]
moncontrol --help [--json]
```

### Commands

| Command | Offline? | Description |
| --- | --- | --- |
| `list` | No | Discover connected supported MSI monitors, showing HID path, model name, USB product string, and serial number. |
| `settings` | No | Print the setting catalog for `--model <key>` (defaults to `mpg322ur_qd_oled_x24`), including risk tier, value domain, `ui_offset`, and notes. |
| `show` | No | Read a stable snapshot of the monitor: model, HDR state, picture mode, and every catalogued setting (plus UART version on short-command models). |
| `get <id>` | No | Read one catalogued setting by ID along with model, HDR state, and current picture mode. |
| `dump` | No | Read stable raw `values` and `status` reports as uppercase hex (does not query HDR). |
| `probe` | No | Read-only probe of any MSI monitor (supported or not) using the fixed read list. Outputs a report for a GitHub issue with no HID path, serial number, or EDID. |
| `set <id> <value>` | No | Plan (and with `--apply`, send and verify) a single setting change. `<value>` is an integer in protocol units. |
| `mode <mode> [--gi <file>]` | No | Use the saved profile for the current model or supply an export with `--gi`. Only mode-scoped picture settings are applied. |
| `-h`, `--help` | Yes | Show usage and option summary. |

### Flags

| Flag | Valid on | Description |
| --- | --- | --- |
| `--device <path>` | `show`, `get`, `dump`, `probe`, `set`, `mode` | Select a specific monitor by HID path (from `moncontrol list`). Required when more than one supported monitor is connected. |
| `--model <key>` | `settings` | Model key for the app’s catalog (for example, `mpg322ur_qd_oled_x24`). Defaults to `mpg322ur_qd_oled_x24`. |
| `--gi <file>` | `mode` | Path to a Gaming Intelligence profile export file (`.txt` or `.json`). Optional. Overrides the app’s saved copy for this request. |
| `--confirm` | `set`, `mode` | Preview a confirmed plan (side effects or mode switch) in a dry run and print its fingerprint and re-run command. Refused if combined with `--apply` without `--confirm-plan`. |
| `--confirm-plan <fingerprint>` | `set`, `mode` | Confirm the exact reviewed plan (16 hex digits). Required to `--apply` a change with side effects or a mode switch. |
| `--from-mode <mode>` | `set`, `mode` (with `--confirm-plan`) | Picture mode the reviewed plan started from. Required with `--confirm-plan` on `mode`. |
| `--apply` | `set`, `mode` | Send the planned write over HID and verify read-back. Without `--apply`, zero HID writes occur. |
| `--fast` | `probe` | Skip the 100 ms pause before each read during `probe`. |
| `--json` | All commands | Emit strictly one JSON object on stdout for both success and error. |
| `-h`, `--help` | Top-level or any known command | Show help text. |

## `value` vs `ui_value`

`show` and `get` report both:

- `value`: the **protocol unit** accepted by `moncontrol set <id> <value>`.
- `ui_value`: the value displayed in the monitor OSD (`ui_value = value + ui_offset`).

Settings with a non-zero `ui_offset`—such as OLED Care reducing levels (`static_screen_level`, `multi_logo_level`, `taskbar_level`, `boundary_level`, `v_split_level`, `multi_icon_level`, `auto_dim_level`) and `corner_uniformity`—use `ui_offset = 1` (1-based in the OSD, 0-based in the protocol).

Check `moncontrol settings --json` (or the human output `set = UI - 1`) before calling `set`, and pass `value = ui_value - ui_offset`.

## Dry Run, Review, and Confirm Flow

1. **Preview (dry run):** Omit `--apply` to plan from a stable double-read with zero HID writes:

   ```sh
   moncontrol set gamma 4
   ```

   If the monitor is already at that value, `result` is `"no_change"`. Otherwise `result` is `"dry_run"`.

2. **Apply a safe change with no side effects:**

   ```sh
   moncontrol set gamma 4 --apply
   ```

3. **Review a change with side effects or a picture-mode switch:**
   Since 0.2.1, `mode fps` uses the FPS profile the app saved for the connected model. To use a Gaming Intelligence export, include `--gi <file>` in both the preview and apply commands. If profiles are still loading, retry after `busy`. If an edit to the saved copy changes the reviewed plan, apply returns `plan_changed` without sending.

   Running `set` (when interlocks change other settings) or `mode` without confirmation exits `3` with `needs_confirmation`, listing the requested `change`, every `effect`, the starting `from_mode`, and the 16-hex-digit `fingerprint`. You can also preview a confirmed plan in a dry run with `--confirm`:

   ```sh
   moncontrol mode fps --confirm
   ```

   The output prints the exact re-run command with `--confirm-plan <fingerprint> --from-mode <mode> --apply`.

4. **Apply the reviewed plan:**

   ```sh
   moncontrol mode fps --confirm-plan <fingerprint> --from-mode <mode> --apply
   ```

   - Passing `--confirm --apply` without `--confirm-plan` is refused with `unreviewed_confirm` (exit `3`, nothing sent).
   - Inside the write transaction, the monitor is re-read and re-planned. If the plan or starting mode changed since review, nothing is sent and `moncontrol` exits `3` with `plan_changed` (including the new plan and fingerprint) or `mode_changed`.

## Routing Through the Desktop App

Starting with 0.2.0, open MonControl before using any CLI command except help, including `settings`. Update manually installed CLI copies alongside the app. MonControl updates copies it manages automatically.

Catalog queries need no connected monitor. The CLI sends the contents of the `--gi` file to the app for parsing and keeps the path local. Encoded requests are limited to 2 MiB and responses to 256 KiB. Unidentified devices have a null `model`.

For device commands:

1. `moncontrol` first connects to the running desktop app's local IPC server (protocol v18, owner-private NDJSON over a Unix domain socket or Windows Named Pipe). Override the endpoint with `MONCONTROL_IPC_ENDPOINT` if needed.
2. When routed through the app, the app's single HID worker thread handles the request so HID access is never contested and the UI updates immediately after writes.
3. Device commands require the MonControl app. If the CLI reports `app_not_running`, open MonControl or restart it if it is already running. On Linux, closing the main window quits the app by default. Enable the preference to keep it running after the window closes to continue using the CLI.
4. If the running app uses a different IPC protocol version, `moncontrol` fails with `daemon_version_mismatch` rather than bypassing the app. Update the CLI from **Preferences → Command-line tool (moncontrol)**.

## JSON Output Shapes

With `--json`, `moncontrol` writes a single JSON line to stdout and nothing to stderr (on an interactive terminal, `probe` shows a transient progress line on stderr and erases it before printing the JSON).

### `list --json`

```json
{
  "devices": [
    {
      "path": "<hid-path>",
      "model": "mpg322ur_qd_oled_x24",
      "model_key": "mpg322ur_qd_oled_x24",
      "model_name": "MSI MPG 322UR QD-OLED X24",
      "product": "<usb-product-or-null>",
      "serial": "<serial-or-null>"
    }
  ]
}
```

### `settings --json`

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "model_key": "mpg322ur_qd_oled_x24",
  "model_name": "MSI MPG 322UR QD-OLED X24",
  "settings": [
    {
      "id": "brightness",
      "label": "Brightness",
      "group": "image",
      "domain": { "kind": "range", "min": 0, "max": 100 },
      "risk": "safe",
      "evidence": "endpoints_observed",
      "ui_offset": 0,
      "notes": "..."
    }
  ]
}
```

`domain.kind` is one of `numeric`, `bool`, `range` (`min`, `max`), `enum` (`options`: `[[value, label], ...]`), `position` (`max`), or `color`. `risk` is `safe`, `side_effects`, or `blocked`.

### `show --json` and `get --json`

`show --json`:

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "hdr_active": false,
  "snapshot": {
    "mode": "user",
    "available_modes": ["eco", "user", "..."],
    "settings": [
      {
        "id": "brightness",
        "label": "Brightness",
        "group": "image",
        "value": 70,
        "ui_value": 70,
        "available": true,
        "writable": true,
        "risk": "safe",
        "domain": { "kind": "range", "min": 0, "max": 100 },
        "notes": "..."
      }
    ]
  }
}
```

`get <id> --json` returns `{ "model", "hdr_active", "mode", "setting" }` (same `SettingView` object). On short-command models, `hdr_active` may be `null` (not reported) and both `show` and `get` include `"uart_version": <number-or-null>`.

### `dump --json`

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "values": "<uppercase-hex>",
  "status": "<uppercase-hex>"
}
```

### `probe --json`

```json
{
  "moncontrol_version": "0.1.0",
  "usb": { "vendor_id": "1462", "product_id": "3FA4", "interface": 0 },
  "product": "<usb-product-or-null>",
  "model_index": 142,
  "model": "mpg322ur_qd_oled_x24",
  "uart_version": 21,
  "pause": true,
  "elapsed_ms": 1234,
  "stopped_early": false,
  "replies": [
    { "id": 16, "name": "Brightness", "status": "value", "value": 70, "raw": "..." }
  ]
}
```

`replies[].status` is `"value"`, `"no_reply"`, or `"malformed"`.

### `set --json` and `mode --json`

Dry run (`result`: `"dry_run"` or `"no_change"`; each entry in `plan.wire_changes` has `{ "offset": <usize>, "from": <u8>, "to": <u8> }`):

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "result": "no_change",
  "plan": {
    "model": "mpg322ur_qd_oled_x24",
    "id": "gamma",
    "value": 4,
    "change": { "kind": "setting", "id": "gamma", "from": 4, "to": 4 },
    "effects": [],
    "wire_changes": []
  },
  "change": { "kind": "setting", "id": "gamma", "from": 4, "to": 4 },
  "fingerprint": "00000000000000ab",
  "from_mode": "user"
}
```

Applied and verified (exit `0`; `plan` has the same shape as above):

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "result": "verified",
  "plan": {}
}
```

Applied but unverified (exit `4`; `plan` has the same shape as above):

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "result": "unverified",
  "plan": {},
  "mismatched": [72],
  "error": { "kind": "verification_mismatch", "message": "device state differs from plan at payload offsets [72]" }
}
```

For `verification_read_failed`, `mismatched` is `[]`.

### Error JSON

General error (exit `1` or `2`):

```json
{ "error": { "kind": "usage", "message": "unknown flag --aply" } }
```

`multiple_devices` (exit `2`) adds `"devices": [...]` inside `error`.

Protocol refusal (exit `3`):

```json
{
  "error": {
    "kind": "refusal",
    "message": "mprt changes other settings; confirmation required",
    "refusal": {
      "code": "needs_confirmation",
      "id": "mprt",
      "effects": [{ "id": "adaptive_sync", "from": 1, "to": 0 }],
      "change": { "kind": "setting", "id": "mprt", "from": 0, "to": 1 },
      "from_mode": "user",
      "fingerprint": "00000000000000ab"
    },
    "effects": [{ "id": "adaptive_sync", "from": 1, "to": 0 }],
    "change": { "kind": "setting", "id": "mprt", "from": 0, "to": 1 },
    "from_mode": "user",
    "fingerprint": "00000000000000ab"
  }
}
```

(`effects`, `change`, `from_mode`, and `fingerprint` at the top level of `error` are present on `needs_confirmation` and `plan_changed`.)

## Exit Codes

| Code | Meaning |
| --- | --- |
| `0` | Success (`list`, `settings`, `show`, `get`, `dump`, `probe`, `--help`, `dry_run`, `no_change`, or `--apply` `verified`). |
| `1` | Device, HID, daemon/IPC, file I/O, or Gaming Intelligence export error. If the IPC connection drops during `--apply` (`daemon_error`), the monitor state is uncertain: run `moncontrol show` before doing anything else. |
| `2` | Usage error, unknown model/mode/setting, missing mode in export, wrong model for export, or multiple connected monitors without `--device`. |
| `3` | Protocol safety refusal (`error.kind == "refusal"`). Nothing was sent. |
| `4` | Write was sent over HID, but post-write verification failed (`verification_mismatch` or `verification_read_failed`). Stop and inspect with `moncontrol show` rather than resending blindly. |

## Error Kinds

| `error.kind` | Exit | Meaning |
| --- | --- | --- |
| `not_found` | `1` | No supported MSI monitor found (or not found at `--device`). |
| `busy` | `1` | Device lock is held by another program (for example, MSI Gaming Intelligence). |
| `timeout` | `1` | Timed out waiting for a monitor reply. |
| `bad_response` | `1` | Unexpected or malformed HID reply. |
| `model_mismatch` | `1` | Connected monitor does not match the expected model (also returned by the daemon when a monitor reports an unregistered model index). |
| `unknown_model` | `2` | Unknown model key for `settings --model`. |
| `unsupported_request` | `1` | Update the app. It rejected an unknown operation or field before any write. |
| `unknown`, `unverifiable` | `4` | The result could not be confirmed. Stop without resending. |
| `app_not_running` | `1` | No service is listening. Open or restart MonControl. |
| `unsupported` | `1` | Connected model does not support the requested operation. |
| `hid_error` | `1` | Low-level `hidapi` error. |
| `codec_error` | `1` | Report decoding error. |
| `daemon_version_mismatch` | `1` | CLI and running app IPC protocol versions differ; update the CLI from Preferences. |
| `daemon_error` | `1` | IPC connection, transport, or daemon request error. If this happens during `--apply`, the monitor state is uncertain; run `moncontrol show` before doing anything else. |
| `stale_reminder` | `1` | Reminder event is no longer active. |
| `invalid_reminder_reply` | `1` | Reminder reply is not valid for the event/model. |
| `io_error` | `1` | Failed to read a local file (such as `--gi`). |
| `invalid_gi_export` | `1` | Failed to parse a Gaming Intelligence export file. |
| `usage` | `2` | Invalid command, flag, arity, integer value, fingerprint, or mode key syntax. |
| `unknown_setting` | `2` | Setting ID does not exist for the connected model. |
| `unknown_mode` | `2` | Picture mode key is not recognized for the model. |
| `no_saved_profile` | `2` | No saved copy for this mode on this model. See `error.saved_modes` for available keys. |
| `missing_mode` | `2` | `--gi` export file does not contain a profile for the requested mode. |
| `wrong_model` | `2` | `--gi` export file belongs to a different monitor model. |
| `multiple_devices` | `2` | More than one supported monitor is connected; pass `--device <path>`. |
| `refusal` | `3` | Protocol safety refusal (see `error.refusal.code` below). |
| `verification_mismatch` | `4` | Post-write read-back differed from expected values at `mismatched` payload offsets. |
| `verification_read_failed` | `4` | Write was sent, but post-write read-back failed (`mismatched` is `[]`). |

## Refusal Codes (`error.refusal.code`)

Refusals exit with code `3` and send zero HID writes (except `unknown_setting` and `mode`'s `wrong_model`, which the CLI maps to exit `2`):

| Code | Meaning |
| --- | --- |
| `unknown_setting` | Setting ID is not in the model's catalog (mapped to exit `2` `unknown_setting` by the CLI). |
| `blocked` | Setting is read-only by safety policy (for example, `input_source`, `type_c_pd_charge`, `kvm_upstream`, `pbp`, `presence_sensing`, `adaptive_dim`, or `mode` via `set`). |
| `out_of_domain` | Value is outside the setting's allowed protocol domain. |
| `not_available` | Monitor status marks the setting disabled or overridden right now. |
| `hdr_unknown` | Dedicated HDR query and status report are unknown or disagree. |
| `not_available_in_hdr` | Setting cannot be written while HDR is on. |
| `mode_not_available_in_hdr` | Picture mode (`srgb`, `adobe_rgb`, `display_p3`, or `black_white`) cannot be applied while HDR is on. |
| `needs_confirmation` | Change affects other settings or switches picture mode; review `change` and `effects`, then re-run with `--confirm-plan`. |
| `plan_changed` | Monitor state changed after the plan was reviewed; nothing was sent. Review the new `change`, `effects`, and `fingerprint`. |
| `starting_mode_unknown` | Monitor's current picture mode is unrecognized, or the review did not name it. |
| `unreviewed_confirm` | `--confirm --apply` was passed without `--confirm-plan <fingerprint>`. |
| `mode_changed` | Monitor's picture mode changed since the plan was reviewed; nothing was sent. |
| `protected_field_touched` | Planned payload would modify a protected byte offset. |
| `preliminary_write_required` | Change would require a two-step write, which MonControl refuses. |
| `codec` | Payload encoding error. |
| `mode_unavailable` | Picture mode is disabled in the status report right now. |
| `wrong_model` | Stored profile belongs to a different monitor model (mapped to exit `2` `wrong_model` by `mode`). |
| `read_only_model` | Connected monitor model is supported read-only. |
