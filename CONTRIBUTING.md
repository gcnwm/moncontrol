# Contributing to MonControl

Thank you for contributing. Read [AGENTS.md](AGENTS.md) for architecture and safety details; for desktop UI changes, also read [crates/moncontrol-app/AGENTS.md](crates/moncontrol-app/AGENTS.md) and [crates/moncontrol-app/DESIGN.md](crates/moncontrol-app/DESIGN.md).

## Prerequisites

- **Rust** `1.100` (edition 2024) with `clippy` and `rustfmt`
- **NSH CLI** `0.11.0` (for `nsh check` and `nsh package`)
- **Linux:** GTK 4.14+ (Ubuntu 22.04's system GTK 4.6 is too old) and `appimagetool` for AppImage builds
- **Windows:** Inno Setup 6 (`iscc.exe`) for `.exe` installers

## Build

```sh
cargo build --workspace --all-targets
cd crates/moncontrol-app && nsh check
```

## Formatting

CI refuses Rust code that `cargo fmt --all` would change. To check it before each commit, turn on the hook once per clone:

```sh
git config core.hooksPath .githooks
git config blame.ignoreRevsFile .git-blame-ignore-revs  # git blame skips the formatting commit
```

## Tests

Some integration tests read private hardware captures and golden vectors from `research/` (not included in the public repository).

### Without `research/`

These checks run without `research/`. CI (`.github/workflows/ci.yml`) runs them on macOS and Windows for every pull request, except `cli_smoke`. `scripts/app-flows.sh` runs the headless app flows in several processes:

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --lib --test cli_smoke --test single_instance --test packaging --test repo_rules
cargo test --locked --workspace \
  --test mag271kpd7 --test mag322urd16 --test mag401qr20 --test meg_x \
  --test mpg271qr_qd_oled_x50 --test mpg341cqr_qd_oled_x36 --test mpgoled322urdy24 \
  --test short --test short_models -- --skip every_uart_range_matches_the_gi_extraction
scripts/app-flows.sh
(cd crates/moncontrol-app && nsh check)
```

### Requiring `research/`

`cargo test --workspace` and `scripts/verify.sh` require `research/` for:

- `moncontrol-protocol`: `golden`, `hdr`, `model`, `profiles`, `safety`, `screen_size`, and the GI extraction comparison in `short_models`
- `moncontrol-daemon`: integration tests in `crates/moncontrol-daemon/tests/`
- `moncontrol-cli`: unit tests in `crates/moncontrol-cli/src/tests.rs`
- `moncontrol-app`: `crosshair_picker`, `profile_storage`

## Safety Rules

MonControl enforces seven write-planning invariants in `moncontrol-protocol`. In brief:

1. Require two identical snapshots before planning.
2. Only write catalogued settings within evidenced domains.
3. Require confirmed HDR agreement; follow HDR disable rules when HDR is on.
4. Apply interlocks, protect reserved offsets, and pin confirmed writes to a plan fingerprint and starting mode.
5. Refuse two-step writes.
6. Re-read and verify every write after sending.
7. Never send raw HID bytes from the UI or over IPC.

See [AGENTS.md](AGENTS.md#safety-invariants--do-not-break-these) for the full invariants, plus the experimental-write rules and crate boundaries enforced by `tests/repo_rules.rs` (exact `=` dependency pins, no I/O in `moncontrol-protocol`, no direct `moncontrol-hid` in `moncontrol-app`, no `research/` imports in production code).

## Helping with an Unsupported or Read-Only Model

You do not need to write code to help add or unlock a monitor model:

- **Unsupported monitor:** Open a [monitor report](https://github.com/gcnwm/moncontrol/issues/new?template=monitor-report.yml) with the output from **Preferences → Diagnostics → Diagnostic report → Create…** or `moncontrol probe`. Both only read settings and exclude serial numbers.
- **Read-only short-command model:** Install a `dev` build, enable **Preferences → Experimental → Try changing brightness and contrast** (available on models that report HDR), try changing Brightness and Contrast, and attach the resulting **Diagnostic report** to a monitor report issue.
- **Admitting new values or writable models:** Every domain widening or writable model requires OSD read-back evidence and a verified `--apply` write before merge.

## Pull Requests

- Branch from the latest `main` (`feat/<issue>-<slug>` or `fix/<issue>-<slug>`) and reference the issue (`Closes #<n>`).
- Add a test for each new behavior or regression risk.
- **Checks:** While developing, run only the unit tests and named flows your change affects. When the PR is finished, run the offline checks above once, or `scripts/verify.sh` if you have `research/`, and again after any later code change.
- **UI screenshots:** For UI changes, always set `MONCONTROL_DEMO_SNAPSHOT` so the test host never opens against a real monitor. Without `research/`, any short-command model key works (for example, `MONCONTROL_DEMO_SNAPSHOT=mpg271qrx_qd_oled nsh test --target macos --filter "page <key>"`); testing the writable model needs a snapshot path from `research/`. Use `--filter "page <key>"` for each affected page, or omit `--filter` when changing a shared control.
- **Never touch a real monitor:** Never test against your real monitor during automated runs, and do not run `nsh run` or bare `cargo run -p moncontrol-app` in tests (they share the installed app's storage).
- For changes that need hardware verification (`needs-hardware`), include a `## Hardware test` checklist in the PR description with exact dry-run, `--apply`, `show`, and restore commands.
- State clearly what changed, why, what was verified, and what was not verified.
