# moncontrol

Safe, cross-platform control of the **MSI MPG 322UR QD-OLED X24** (USB `1462:3FA4`, HID interface 0) without MSI Gaming Intelligence.

## Crates

| Crate | Purpose |
| --- | --- |
| `x24-protocol` | Pure protocol model: read parsers, 256-byte combined write builder, interlock rules, safety planner. No I/O. |
| `x24-hid` | hidapi transport: discovery, Feature report `0x11` exchange with header matching, HDR read, write ACK, `USB_HID` mutex shared with the vendor DLL. |
| `x24-cli` | `x24` command-line tool. Writes are dry-run unless `--apply`. |
| `moncontrol-server` | Local HTTP API + web UI. |

## How writes stay safe

Gaming Intelligence changes almost every X24 setting by rewriting the whole 256-byte settings report. `x24-protocol` reproduces that byte for byte and adds checks the app does not have:

1. Read values and status twice and require identical snapshots.
2. Only settings in `settings.rs` are writable, each with an evidence-backed value domain. Input source, KVM, PBP, Type-C charging, presence sensing and picture mode are read-only.
3. Refuse when HDR is on or unknown (standard HDR read plus availability report), when the monitor reports the field unavailable, or when the app would need a two-step write.
4. Apply the app's interlock rules, then review the actual outgoing bytes: protected offsets must not change, and side effects on other settings need explicit confirmation.
5. After sending, re-read and verify every written byte.

## Verification

- `tests/golden.rs`: 223 real device snapshots and 1,947 single changes, compared with output from the app's own code (`research/tools/oracle`). All byte-exact.
- `tests/safety.rs`: planner safety properties on captured states.
- Live (Windows, 2026-11-04): brightness 70→69→70 via combined write, verified each step; before/after reports byte-identical (`research/rust-live-write-brightness.txt`).
- Not yet run on Linux/macOS.

## Usage

```sh
cargo test --workspace
cargo run -p x24-cli -- show
cargo run -p x24-cli -- set gamma 4            # dry run: shows bytes and side effects
cargo run -p x24-cli -- set gamma 4 --apply    # send and verify
MONCONTROL_TOKEN=<16+ chars> cargo run -p moncontrol-server   # http://127.0.0.1:8724
```

API (all `/api` routes need `Authorization: Bearer <token>`):

- `GET /api/v1/catalog`: settings, domains, risk
- `GET /api/v1/devices`
- `GET /api/v1/state`: current values, availability, HDR
- `POST /api/v1/settings/{id}` `{"value": n, "confirm": bool, "dry_run": bool}`: 428 = confirmation needed, 422 = refused

The server binds to loopback only. `--allow-remote` serves plain HTTP; put it behind a TLS proxy.

## Platform notes

- Windows: works with the stock HidUsb driver.
- Linux: needs a udev rule for hidraw access, e.g. `SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1462", ATTRS{idProduct}=="3fa4", TAG+="uaccess"`.
- Close Gaming Intelligence for best results; both share the `USB_HID` lock on Windows, but the app also polls the monitor in the background.
