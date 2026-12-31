# MonControl

English | [简体中文](README.zh-CN.md)

Safe, cross-platform control of supported MSI monitors over USB HID — without MSI Gaming Intelligence.

MonControl provides a native desktop app (tray panel + full OSD-mirrored settings window) and a scriptable CLI (`moncontrol`) with dry-run planning, interlock review, and post-write verification.

**Documentation:** [User Guide](docs/guide.md) · [CLI Reference](docs/cli.md) · [Contributing](CONTRIBUTING.md)

> **Screenshots below** show the app with settings read from a real **MSI MPG 322UR QD-OLED X24**; the usage times are examples.

<p align="center">
  <img src="docs/screenshots/overview.png" alt="MonControl Overview, light and dark — OLED Care, status and quick controls" width="88%" />
</p>
<p align="center">
  <img src="docs/screenshots/modes.png" alt="MonControl Modes — Picture modes and settings" width="49%" />
  <img src="docs/screenshots/gaming.png" alt="MonControl Gaming Features" width="49%" />
</p>
<p align="center">
  <img src="docs/screenshots/ai-navigator.png" alt="MonControl AI Navigator" width="57%" />
  <img src="docs/screenshots/tray.png" alt="MonControl tray panel — quick controls" width="40%" />
</p>

## Features

- **Native desktop app (macOS, Windows, Linux)** — Lightweight tray panel for quick adjustments (brightness, SDR brightness, Low Blue Light, OLED Care toggles, Panel Protect) and a full main window organized to mirror the monitor's OSD (`Overview`, `AI Navigator`, `Gaming Features`, `Modes`, `Input Source`, `PIP/PBP`, `OLED Care`, `General`, `Preferences`). Overview shows the panel's care and the monitor's status, with the quick controls you pick.
- **Bilingual UI** — English and Simplified Chinese, switchable in Preferences.
- **OLED Care & Panel Protect** — Tracks panel usage and time since last cleaning, triggers Panel Protect cleaning with confirmation, and offers opt-in native Panel Protect reminder notifications.
- **HDR-aware writes** — Works while HDR is active: OSD-disabled items are greyed out cleanly, HDR Brightness is exposed under DisplayHDR (including under EOTF Boost), and HDR state must be confirmed by both the dedicated HDR read and the status report before any write.
- **Picture modes & profiles** — Automatically backs up SDR picture-mode settings, supports full profile backup/restore, and imports Gaming Intelligence profile exports (`.txt`).
- **Safe CLI & agent skill** — `moncontrol` defaults to dry-run (`--apply` to write), emits single-object JSON with `--json`, automatically shares the running app's monitor connection over local IPC, and ships an agent skill at [`skills/moncontrol/SKILL.md`](skills/moncontrol/SKILL.md).
- **Self-updating releases** — macOS (Apple Silicon) and Windows (x86_64) packages support automatic updates on both `stable` and `dev` channels.

## Supported Monitors & Compatibility

| Model | Protocol Key | USB VID:PID | Interface | Status |
| --- | --- | --- | --- | --- |
| **MSI MPG 322UR QD-OLED X24** | `mpg322ur_qd_oled_x24` | `1462:3FA4` | HID 0 | Supported & verified (Windows, macOS) |
| **MSI MPG 271QR QD-OLED X50** | `mpg271qr_qd_oled_x50` | `1462:3FA4` | HID 0 | Read-only: settings are shown, every change is refused. Not yet tested on the monitor. |
| **MSI MPG 341CQR QD-OLED X36** | `mpg341cqr_qd_oled_x36` | `1462:3FA3`, `1462:3FA4` (not yet reported; MSI's Gaming Intelligence IDs) | HID 0 | Read-only: settings are shown, every change is refused. Not yet tested on the monitor. |
| **MSI MAG271KPD7** | `mag271kpd7` | `1462:3FA3`, `1462:3FA4` (not yet reported; MSI's Gaming Intelligence IDs) | HID 0 | Read-only: settings are shown, every change is refused. Not yet tested on the monitor. |
| **MSI MEG X** | `meg_x` | `1462:3FA3`, `1462:3FA4` (not yet reported; MSI's Gaming Intelligence IDs) | HID 0 | Read-only: settings are shown, every change is refused. Not yet tested on the monitor. |
| **MSI MPGOLED322URDY24** | `mpgoled322urdy24` | `1462:3FA3`, `1462:3FA4` (not yet reported; MSI's Gaming Intelligence IDs) | HID 0 | Read-only: settings are shown, every change is refused. Not yet tested on the monitor. |
| **MSI MAG401QR20** | `mag401qr20` | `1462:3FA3`, `1462:3FA4` (not yet reported; MSI's Gaming Intelligence IDs) | HID 0 | Read-only: settings are shown, every change is refused. Not yet tested on the monitor. |
| **MSI MAG322URD16** | `mag322urd16` | `1462:3FA3`, `1462:3FA4` (not yet reported; MSI's Gaming Intelligence IDs) | HID 0 | Read-only: settings are shown, every change is refused. Not yet tested on the monitor. |

**Also read-only, and not yet tested on a monitor:** these models answer one setting at a time, so a full read
takes a few seconds, and a setting the monitor doesn't answer for shows as "—". Their USB IDs are assumed to be
`1462:3FA3` or `1462:3FA4` (HID 0), Gaming Intelligence's own two.

- **MPG:** MPG242RX60N, MPG271QRX QD OLED, MPG272URX QD OLED, MPG273CQR, MPG273CQR QD, MPG273CQRX QD, MPG274URDFWE16M, MPG274URF QD, MPG275CQRXF, MPG321CURX QD OLED, MPG321QRF QD, MPG321UR QD, MPG321UR QD Xbox Edition, MPG321URX QD OLED, MPG321URXW QD OLED, MPG322URX QD OLED, MPG323CQR, MPG325CQRXF, MPG341CQPX QD OLED, MPG341QR, MPG345CQR QD, MPG346CQRFX24, MPG491CQP QD OLED, MPG491CQPX QD OLED
- **MEG:** MEG342C QD OLED
- **MAG:** MAG272URDFE16, MAG273CQR, MAG274QRF QD E2, MAG274QRF QD E2 MH, MAG274UPF, MAG275CQRF QD, MAG275CQRF QD E2, MAG275CQRXF, MAG321QR QD, MAG322UPF, MAG322URDFE16, MAG323UPF, MAG325CQRF QD, MAG325CQRF QD E2, MAG325CQRXF, MAG341CQP QD OLED, MAG401QR

**Older models, also read-only and not yet tested:**

- **MPG:** MPG27C, MPG27CQ, MPG27CQ2, MPG341CQR, MPG341CQRV, MPG343CQR
- **MAG:** MAG240CR, MAG241C, MAG241CR, MAG245R, MAG245R2, MAG251RX, MAG270CR, MAG271C, MAG271CQP, MAG271CQR, MAG271CR, MAG271QR, MAG271R, MAG271V, MAG271VCR, MAG272, MAG272C, MAG272CQP, MAG272CQR, MAG272CR, MAG272CRX, MAG272QP, MAG272QR, MAG272R, MAG273, MAG2732, MAG273R, MAG273R2, MAG274, MAG2742, MAG274CP, MAG274QRF, MAG274QRF QD, MAG274QRX, MAG274R, MAG274R2, MAG275R, MAG275R2, MAG281URF, MAG281URV, MAG301CR, MAG301CR3, MAG301RF, MAG321CQR, MAG321CURV, MAG321QR, MAG322C, MAG322CQP, MAG322CQR, MAG322CQRV, MAG322CR, MAG324CP
- **AG:** AG321CQR, AG321CR
- **PAG:** PAG304CR2

Some of these may use other USB IDs (`0416:5020` or `1038:1126`, which Gaming Intelligence also accepts). MonControl doesn't look for
those until an owner confirms one, so such a monitor isn't found. If yours isn't, please open a monitor report.

A model's key is its name in lower case with underscores, such as `mpg271qrx_qd_oled`.

Several models share one USB ID, so MonControl identifies the monitor by the model index it reports.

**Is your MSI monitor missing?** Open a [monitor report](https://github.com/gcnwm/moncontrol/issues/new?template=monitor-report.yml) with the text from Preferences > Diagnostic report, or from `moncontrol probe`. Both only read settings, take up to a minute, and leave out serial numbers. The app never sends the report by itself.

**Other MSI Gaming Intelligence monitors:** USB HID captures indicate that other MSI monitors supported by Gaming Intelligence use the same HID feature-report transport architecture. MonControl isolates all model-specific byte layouts, value domains, and interlock rules behind `moncontrol-protocol`'s model registry (`ModelId`, `ModelInfo`, `MODELS`), so the daemon, CLI, and desktop app do not need model-specific code. A model stays read-only until offline tests show that MonControl sends the same bytes as Gaming Intelligence for it. Tests on a real monitor are recorded separately.

## Installation

Download packaged builds from [GitHub Releases](https://github.com/gcnwm/moncontrol/releases):

- **Stable releases (`vX.Y.Z`)** — Tagged releases for daily use.
- **Dev builds (`dev` prerelease)** — Rolling builds updated daily when `main` changes. Dev builds follow the `dev` update feed; stable builds follow `releases/latest`.

### macOS (Apple Silicon)

1. Download `MonControl-<version>-<build>-macos-arm64.dmg` from Releases and drag **MonControl** to `/Applications`.
2. Connect the monitor's USB upstream cable (USB-B or USB-C).
3. Launch MonControl. If the build is ad-hoc signed, allow it via **System Settings → Privacy & Security** on first launch.
4. Optional: open **Preferences** to install the bundled `moncontrol` CLI into your user PATH and enable **Open at login**.

### Windows (x86_64)

1. Download the per-user Inno Setup installer (`MonControl-<version>-<build>-windows-x86_64-setup.exe`) or the portable archive (`MonControl-<version>-<build>-windows-x86_64-portable.zip`) from Releases.
2. **Close MSI Gaming Intelligence** before using MonControl (MonControl acquires the vendor `USB_HID` mutex, but closing Gaming Intelligence prevents background polling conflicts).
3. Run the installer (no administrator privileges required; optionally add `moncontrol.exe` to your user `PATH` during setup or from **Preferences**).

### Linux

Linux packages are built locally (CI currently publishes macOS and Windows binaries):

1. Build an AppImage or tarball with `scripts/package.sh linux` (see [Building & Packaging](#building--packaging)).
2. Install the USB `hidraw` udev rule once so MonControl can talk to the monitor without running as root:

   ```sh
   sudo install -m 644 packaging/linux/70-moncontrol.rules /etc/udev/rules.d/70-moncontrol.rules
   sudo udevadm control --reload-rules
   ```

   You can also print the bundled rule directly from an AppImage without extracting:

   ```sh
   ./MonControl-<version>-<build>-linux-<arch>.AppImage --print-udev-rules
   ```

3. Unplug and reconnect the monitor's USB cable. See [`packaging/linux/README-udev.txt`](packaging/linux/README-udev.txt) for details and removal instructions.

## CLI Usage

Install `moncontrol` from **Preferences → Command-line tool (moncontrol)** in the desktop app, or run it from source with `cargo run -p moncontrol-cli -- ...`. See the [CLI Reference](docs/cli.md) for all commands, flags, JSON schemas, exit codes, and error kinds.

Starting with 0.2.0, open MonControl before using any CLI command except help, including `settings`. Update manually installed CLI copies alongside the app. MonControl updates copies it manages automatically. If the CLI reports `app_not_running`, open MonControl or restart it if it is already running. On Linux, closing the main window quits the app by default. Enable the preference to keep it running after the window closes to continue using the CLI.

```sh
# Discover connected supported monitors
moncontrol list --json

# Inspect all catalogued settings, value domains, risk tiers, and UI offsets (app required)
moncontrol settings --json

# Read current state or a single setting
moncontrol show
moncontrol get brightness

# Preview a setting change (dry-run by default: 0 HID writes)
moncontrol set gamma 4

# Apply and verify a change on the monitor
moncontrol set gamma 4 --apply

# Preview a change with side effects or a picture-mode switch, then apply the reviewed plan
moncontrol mode fps --confirm
moncontrol mode fps --confirm-plan <fingerprint> --from-mode <mode> --apply
```

Since 0.2.1, `mode fps` uses the FPS profile the app saved for the connected model. To use a Gaming Intelligence export, include `--gi <file>` in both the preview and apply commands.

For AI coding agents and automation workflows, see [`skills/moncontrol/SKILL.md`](skills/moncontrol/SKILL.md).

## How Writes Stay Safe

MSI Gaming Intelligence changes almost every setting by rewriting the entire 256-byte Feature report (`0x11`). `moncontrol-protocol` reproduces that payload byte for byte and adds safety checks the vendor app does not enforce:

1. **Stable double-read** — Reads values and status twice and requires identical snapshots before planning.
2. **Evidence-backed catalog** — Only catalogued settings are writable, each with an evidence-backed value domain. High-risk controls (input source, KVM, PBP, Type-C PD charging, presence sensing, hotkeys, OSD rotate) are read-only.
3. **Strict HDR gating** — Requires agreement between the dedicated HDR read and the status report (`hdr_unknown` refuses all writes otherwise). While HDR is on, HDR-disabled settings and unsupported modes are refused and outgoing payloads follow Gaming Intelligence's HDR disable rules.
4. **Interlock & byte-level review** — Applies interlock rules, verifies no protected offset changes, requires explicit confirmation for side effects, and pins confirmed writes to a `PlanFingerprint` (a digest of the plan) and starting mode.
5. **No two-step writes** — Refuses writes that would require a preliminary hardware write (`PreliminaryWriteRequired`).
6. **Post-write verification** — Re-reads the monitor after sending and verifies every written byte matches the expected state.

## Architecture

| Crate | Purpose |
| --- | --- |
| `moncontrol-protocol` | Pure protocol models (no I/O). Model registry (`ModelId`, `ModelInfo`, `MODELS`) and model-independent planning; `models::mpg322ur_qd_oled_x24` holds the MPG 322UR QD-OLED X24 parsers, 256-byte combined write builder, interlock rules, and safety planner. |
| `moncontrol-hid` | `hidapi` transport: discovery through the model registry, Feature report `0x11` exchange with header matching, HDR read, write ACK, apply + verify, Panel Protect, and cross-process locking (`USB_HID` mutex on Windows; per-user lock on macOS/Linux). |
| `moncontrol-daemon` | Single dedicated HID worker thread, opt-in Panel Protect reminder state machine, and owner-private local NDJSON IPC server. |
| `moncontrol-ipc` | Local messages, framing, endpoint discovery and client. |
| `moncontrol-runtime` | Shared Unix runtime directory for the HID lock and IPC socket. |
| `moncontrol-cli` | `moncontrol` command-line tool. Uses app IPC for device commands, dry-run unless `--apply`. |
| `moncontrol-app` | NSH 0.12.0 desktop app: tray panel and main window (Overview, OSD categories, Modes & GI import, Preferences). macOS, Windows, Linux; English and Chinese. |

## Building & Packaging

### Prerequisites

- **Rust** `1.100` (edition 2024)
- **NSH CLI** `0.12.0` (for `nsh check`, `nsh run`, and `nsh package`)
- **Linux**: GTK 4.14+ (Ubuntu 22.04's system GTK 4.6 is too old) and `appimagetool` for AppImage packaging
- **Windows**: Inno Setup 6 (`iscc.exe`) for `.exe` installers

### Build & Run

```sh
cargo build --workspace --all-targets
cd crates/moncontrol-app && nsh check
cd crates/moncontrol-app && nsh run
```

### Package Locally

Run on the target OS (outputs and `SHA256SUMS` go to `dist/`; pass `--dry-run` / `-DryRun` to preview without building):

```sh
# macOS (.dmg by default; --format zip|both; --sign-identity / --notarize supported)
scripts/package.sh macos

# Linux (.AppImage by default; --format tarball for extracted AppDir)
scripts/package.sh linux
```

```powershell
# Windows (per-user Inno Setup installer + portable ZIP; -Format zip for portable only)
.\scripts\package.ps1
```

### Release Process

1. Bump the version in `crates/moncontrol-app/nsh.json`, `crates/moncontrol-app/Cargo.toml`, and `crates/moncontrol-cli/Cargo.toml` in a PR and merge to `main`.
2. Push tag `vX.Y.Z` on `main`. `.github/workflows/release.yml` runs checks, packages macOS (Apple Silicon) and Windows (x86_64), signs the update manifest (`latest.json`), and publishes the GitHub Release.

## Verification

Full workspace tests include offline golden vectors and captures stored in the separately synced `research/` directory. See [CONTRIBUTING.md](CONTRIBUTING.md#tests) for the full test breakdown.

```sh
# Full suite (requires ../research or ./research fixture directory)
cargo test --workspace

# Data-free checks (no research/ required; CI runs these on every pull request, except cli_smoke)
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --lib --test cli_smoke --test single_instance --test packaging --test repo_rules
scripts/app-flows.sh
(cd crates/moncontrol-app && nsh check)
```

- `tests/golden.rs`: 223 real device snapshots and 1,947 single changes, byte-exact against the vendor oracle.
- `tests/safety.rs`: planner safety properties on captured states, including mode switching and HDR gating.
- `tests/model.rs`, `tests/profiles.rs`: model registry dispatch and Gaming Intelligence export import.
- `moncontrol-app/tests/app.rs`: headless UI, reminder, profile persistence, and CLI installer tests using synthetic reports (runs without `research/`).
- Live hardware verification on Windows (combined write + read-back verification) and macOS (USB-C discovery and stable reads).

## License

[MIT](LICENSE)
