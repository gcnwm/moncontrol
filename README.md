# moncontrol

Safe, cross-platform control of supported MSI monitors without MSI Gaming Intelligence.
Currently supported: **MSI MPG322UR X24** (MPG 322UR QD-OLED X24; USB `1462:3FA4`, HID interface 0).

## Crates

| Crate | Purpose |
| --- | --- |
| `moncontrol-protocol` | Pure protocol models, no I/O. Model registry (`ModelId`, `ModelInfo`, `MODELS`) and model-independent planning; `models::mpg322ur_x24` holds the MPG322UR X24's read parsers, 256-byte combined write builder, interlock rules and safety planner. |
| `moncontrol-hid` | hidapi transport: discovery through the model registry, Feature report `0x11` exchange with header matching, HDR read, write ACK, apply + verify, Panel Protect, `USB_HID` mutex shared with the vendor DLL. |
| `moncontrol-daemon` | Owns the HID worker, serves local IPC and handles opt-in Panel Protect reminders. |
| `moncontrol-cli` | `moncontrol` command-line tool. Writes are dry-run unless `--apply`. |
| `moncontrol-app` | NSH desktop app: tray panel and main window (dashboard, settings, modes & GI import, preferences). macOS, Windows, Linux; Chinese and English. |

## How writes stay safe

Gaming Intelligence changes almost every setting by rewriting the whole 256-byte settings report. The protocol crate reproduces that byte for byte and adds checks the app does not have:

1. Read values and status twice and require identical snapshots.
2. Only catalogued settings are writable, each with an evidence-backed value domain. Input source, KVM, PBP, Type-C charging and presence sensing are read-only.
3. Require agreement between the HDR read and status report. With HDR on, reject settings and modes disabled by the HDR planner. Refuse unavailable fields and two-step writes.
4. Apply the app's interlock rules, then review the actual outgoing bytes: protected offsets must not change, and side effects on other settings need explicit confirmation.
5. Picture mode changes only through `ModelId::plan_switch_mode` with a stored profile: it takes only mode-scoped picture settings and the mode byte from the profile. The apply transaction checks the reviewed plan and starting mode.
6. After sending, re-read and verify every written byte.

## Verification

The offline suite reads captures and golden vectors from the separately synced `research/` directory. Restore that directory before running the workspace tests from a fresh checkout.

- `tests/golden.rs`: 223 real device snapshots and 1,947 single changes, compared with output from the app's own code (`research/tools/oracle`). All byte-exact.
- `tests/safety.rs`: planner safety properties on captured states, including mode switching.
- `tests/model.rs`, `tests/profiles.rs`: registry dispatch and Gaming Intelligence export import.
- `moncontrol-app/tests/app.rs`: the app's flows headless against a fake device built from a captured state.
- Live (Windows, 2026-11-04): brightness 70→69→70 via combined write, verified each step (`research/captures/rust-live-write-brightness.txt`).
- Live (macOS, 2026-11-14): discovery and stable reads (`moncontrol show`).

## Usage

```sh
cargo test --workspace
cargo run -p moncontrol-cli -- show
cargo run -p moncontrol-cli -- set gamma 4            # dry run: shows bytes and side effects
cargo run -p moncontrol-cli -- set gamma 4 --apply    # send and verify
cargo run -p moncontrol-cli -- mode fps --gi research/backup/current_config.txt --confirm   # dry run
cd crates/moncontrol-app && nsh run                    # tray app
```

## License

MIT
