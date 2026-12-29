//! Repository rules that used to live as prose in AGENTS.md. Each test names the rule it enforces;
//! a failure message says what to change. These scan source text, so they need no device and no
//! `research/` checkout.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Every `.rs` file under `dir`, recursively.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d).unwrap_or_else(|e| panic!("read_dir {}: {e}", d.display())) {
            let p = entry.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|e| e == "rs") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn crate_dir(name: &str) -> PathBuf {
    root().join("crates").join(name)
}

const CRATES: [&str; 7] = [
    "moncontrol-protocol",
    "moncontrol-hid",
    "moncontrol-ipc",
    "moncontrol-runtime",
    "moncontrol-daemon",
    "moncontrol-cli",
    "moncontrol-app",
];

/// Lines of code, with `//` comments (including doc comments) removed.
fn code_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.split("//").next().unwrap_or("")))
        .filter(|(_, l)| !l.trim().is_empty())
}

/// `(section, dependency name, version requirement)` for every dependency with a version.
fn versioned_deps(manifest: &str) -> Vec<(String, String, String)> {
    let mut section = String::new();
    let mut out = Vec::new();
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line.trim_matches(|c| c == '[' || c == ']').to_string();
            continue;
        }
        if !section.ends_with("dependencies") {
            continue;
        }
        let Some((name, rhs)) = line.split_once('=') else { continue };
        let rhs = rhs.trim();
        let version = if let Some(s) = rhs.strip_prefix('"') {
            Some(s.split('"').next().unwrap().to_string())
        } else if rhs.starts_with('{') {
            rhs.split_once("version").and_then(|(_, v)| v.split('"').nth(1)).map(str::to_string)
        } else {
            None
        };
        if let Some(v) = version {
            out.push((section.clone(), name.trim().to_string(), v));
        }
    }
    out
}

#[test]
fn dependencies_use_exact_version_pins() {
    let mut bad = Vec::new();
    let manifests =
        std::iter::once(root().join("Cargo.toml")).chain(CRATES.iter().map(|c| crate_dir(c).join("Cargo.toml")));
    for m in manifests {
        for (section, name, v) in versioned_deps(&read(&m)) {
            if !v.starts_with('=') {
                bad.push(format!("{}: [{section}] {name} = \"{v}\"", m.display()));
            }
        }
    }
    assert!(bad.is_empty(), "pin dependencies exactly (`=x.y.z`):\n{}", bad.join("\n"));
}

#[test]
fn protocol_crate_does_no_io() {
    const FORBIDDEN: [&str; 7] =
        ["std::fs", "std::net", "std::process", "std::thread", "std::io", "std::env", "hidapi"];
    let mut bad = Vec::new();
    for f in rust_files(&crate_dir("moncontrol-protocol").join("src")) {
        for (n, line) in code_lines(&read(&f)) {
            if let Some(word) = FORBIDDEN.iter().find(|w| line.contains(*w)) {
                bad.push(format!("{}:{n}: {word}", f.display()));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "moncontrol-protocol must stay I/O-free; move I/O to moncontrol-hid/daemon/cli:\n{}",
        bad.join("\n")
    );
    let deps: Vec<String> = versioned_deps(&read(&crate_dir("moncontrol-protocol").join("Cargo.toml")))
        .into_iter()
        .filter(|(s, _, _)| s == "dependencies")
        .map(|(_, n, _)| n)
        .collect();
    assert_eq!(deps, ["serde_json", "serde"], "moncontrol-protocol takes no new runtime dependency without review");
}

#[test]
fn only_hid_reaches_into_model_internals() {
    // CLI, daemon and app go through `ModelId` methods; only the HID transport needs the codec framing.
    let mut bad = Vec::new();
    for krate in ["moncontrol-cli", "moncontrol-ipc", "moncontrol-daemon", "moncontrol-app"] {
        for f in rust_files(&crate_dir(krate).join("src")) {
            for (n, line) in code_lines(&read(&f)) {
                // With `::`: the bare name is also the model's key.
                if line.contains("mpg322ur_qd_oled_x24::") || line.contains("moncontrol_protocol::models") {
                    bad.push(format!("{}:{n}", f.display()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "call `ModelId` methods instead of `models::<model>` internals:\n{}", bad.join("\n"));
}

/// Series suffixes several monitors share. A suffix glued to its model (`MPGOLED322URDY24`) is a full name.
const SHARED_SUFFIXES: [&str; 4] = ["x24", "x36", "x50", "y24"];

/// Model and panel type that must come right before a suffix, in lowercase without separators.
const FULL_NAMES: [&str; 3] = ["322urqdoled", "271qrqdoled", "341cqrqdoled"];

/// The app's titles leave out the panel type, and macOS calls the MPG 322UR QD-OLED X24 "MPG 322U X24".
const TITLES: [&str; 6] = ["MPG 322UR ", "MPG 322U ", "MPG 271QR ", "MPG 341CQR ", "MPG 322URD ", "MPG 346CQRF "];

/// Files under `research/`, whose names keep the old short form.
const RESEARCH_FILES: [&str; 10] = [
    "-golden",
    "-profile-defaults",
    "-field-domains",
    "-displayhdr-behavior-il",
    "-presence-",
    "-hdr-",
    "-pip-",
    "-dsc-",
    "-ai-",
    "-screen-size-",
];

/// Line numbers in `text` that name a monitor by its suffix alone, in prose or in an identifier.
fn bare_suffixes(text: &str) -> Vec<usize> {
    // Joins wrapped lines, so a name split across two comment lines still reads as one.
    let mut joined = String::new();
    let mut starts = Vec::new();
    for line in text.lines() {
        starts.push(joined.len());
        joined.push_str(line.trim_start_matches(|c: char| c.is_whitespace() || "/!#*>-".contains(c)).trim_end());
        joined.push(' ');
    }
    let lower = joined.to_ascii_lowercase();
    let mut bad = Vec::new();
    for suffix in SHARED_SUFFIXES {
        for (at, _) in lower.match_indices(suffix) {
            let (before, after) = (&joined[..at], &joined[at + suffix.len()..]);
            // `Mpg322urQdOledX24` starts a word at the capital; `0x24` and `MPG346CQRFX24` don't.
            let camel =
                joined.as_bytes()[at].is_ascii_uppercase() && before.ends_with(|c: char| c.is_ascii_lowercase());
            let inside_word = before.ends_with(|c: char| c.is_ascii_alphanumeric()) && !camel;
            if inside_word || after.starts_with(|c: char| c.is_ascii_digit()) {
                continue;
            }
            let model: Vec<char> = before.chars().rev().filter(|c| !" _-".contains(*c)).take(12).collect();
            let model = model.into_iter().rev().collect::<String>().to_ascii_lowercase();
            let research = lower[at..].starts_with("x24") && RESEARCH_FILES.iter().any(|f| after.starts_with(f));
            if FULL_NAMES.iter().any(|n| model.ends_with(n)) || TITLES.iter().any(|t| before.ends_with(t)) || research {
                continue;
            }
            bad.push(starts.partition_point(|s| *s <= at));
        }
    }
    bad.sort();
    bad
}

#[test]
fn bare_suffixes_are_told_from_full_names() {
    for ok in [
        "MSI MPG 322UR QD-OLED X24",
        "/// the MPG 322UR\n/// QD-OLED X24's layout",
        "mpg341cqr_qd_oled_x36::READER",
        "ModelId::Mpg271qrQdOledX50",
        "MPGOLED322URDY24 and MPG346CQRFX24",
        "\"MPG 322UR X24\"",
        "research/golden/x24-golden.json",
        "0x24, x245, 1945x50",
    ] {
        assert_eq!(bare_suffixes(ok), [0usize; 0], "{ok}");
    }
    for bad in [
        "the X24 only",
        "mpg322ur_x24::Mode",
        "Protocol::X24",
        "MPG322UR X24",
        "singleX24",
        "/fake/x24-0",
        "QD-OLED X50",
        "x24_golden",
    ] {
        assert_eq!(bare_suffixes(&format!("\n{bad}")), [2], "{bad}");
    }
}

#[test]
fn monitors_go_by_their_full_name() {
    const TEXT: [&str; 12] = ["rs", "md", "tsx", "sh", "ps1", "yml", "toml", "json", "txt", "rules", "in", "desktop"];
    const SKIP_DIRS: [&str; 5] = ["target", ".nsh", ".agents", "node_modules", "dist"];
    let root = root();
    let mut files: Vec<PathBuf> =
        ["AGENTS.md", "CONTRIBUTING.md", "README.md", "README.zh-CN.md", "Cargo.toml"].map(|f| root.join(f)).to_vec();
    let mut stack = ["crates", "docs", "packaging", "scripts", "skills", ".github"].map(|d| root.join(d)).to_vec();
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display())) {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|e| TEXT.iter().any(|t| e == *t)) {
                files.push(path);
            }
        }
    }
    let mut bad = Vec::new();
    for f in files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        // This file spells out the names it refuses.
        if rel == "crates/moncontrol-protocol/tests/repo_rules.rs" {
            continue;
        }
        bad.extend(bare_suffixes(&rel).iter().map(|_| format!("{rel}: file name")));
        bad.extend(bare_suffixes(&read(&f)).iter().map(|n| format!("{rel}:{n}")));
    }
    assert!(
        bad.is_empty(),
        "several monitors share a suffix; write the full name (`MPG 322UR QD-OLED X24`, `mpg322ur_qd_oled_x24`):\n{}",
        bad.join("\n")
    );
}

#[test]
fn only_the_daemon_depends_on_hid_for_device_access() {
    for krate in ["moncontrol-app", "moncontrol-cli", "moncontrol-ipc", "moncontrol-runtime"] {
        let manifest = read(&crate_dir(krate).join("Cargo.toml"));
        assert!(
            !manifest.lines().any(|l| l.trim_start().starts_with("moncontrol-hid"))
                && versioned_deps(&manifest).iter().all(|(_, n, _)| n != "hidapi"),
            "{krate} must leave device access to the daemon"
        );
    }
}

#[test]
fn production_code_never_reads_research() {
    // `research/` is gitignored evidence; only tests may load it.
    let mut bad = Vec::new();
    for krate in CRATES {
        for f in rust_files(&crate_dir(krate).join("src")) {
            if f.file_name().is_some_and(|n| n == "tests.rs") {
                continue;
            }
            for (n, line) in code_lines(&read(&f)) {
                if line.contains("research") {
                    bad.push(format!("{}:{n}", f.display()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "production code must not depend on research/:\n{}", bad.join("\n"));
}

#[test]
fn generated_fields_keep_their_header_and_imports() {
    let text = read(&crate_dir("moncontrol-protocol").join("src/models/mpg322ur_qd_oled_x24/fields.rs"));
    assert!(
        text.starts_with("// @generated by research/tools/oracle/gen_fields.py"),
        "fields.rs is generated: regenerate it, don't edit it"
    );
    for import in ["use super::Cmd;", "use super::Num;"] {
        assert!(text.contains(import), "fields.rs lost `{import}`; regenerate it with the oracle");
    }
}

#[test]
fn app_colors_come_only_from_theme_json() {
    // User-chosen colors (the crosshair's custom RGB) are data, not theme.
    const USER_COLOR_FILES: [&str; 2] = ["ui/color_field.rs", "ui/position_picker.rs"];
    let src = crate_dir("moncontrol-app").join("src");
    let mut bad = Vec::new();
    for f in rust_files(&src) {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        if USER_COLOR_FILES.contains(&rel.as_str()) {
            continue;
        }
        for (n, line) in code_lines(&read(&f)) {
            let hex = line.match_indices("\"#").any(|(i, _)| {
                let tail: String = line[i + 2..].chars().take_while(char::is_ascii_hexdigit).collect();
                matches!(tail.len(), 3 | 6 | 8)
            });
            if hex || ["Color::rgb", "Color::hsl", "hsla(", "rgba(", "rgb("].iter().any(|p| line.contains(p)) {
                bad.push(format!("{rel}:{n}"));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "add a token to crates/moncontrol-app/theme.json instead of a color literal:\n{}",
        bad.join("\n")
    );
}

#[test]
fn app_pages_never_branch_on_the_os() {
    // Platform differences live in src/ui/{material,tokens}.rs, the shared controls and theme.json.
    let mut bad = Vec::new();
    for dir in ["src/main_window", "src/panel"] {
        for f in rust_files(&crate_dir("moncontrol-app").join(dir)) {
            for (n, line) in code_lines(&read(&f)) {
                if line.contains("target_os") {
                    bad.push(format!("{}:{n}", f.display()));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "move the platform choice into src/ui/tokens.rs or src/ui/material.rs:\n{}",
        bad.join("\n")
    );
}

/// Snake-case names of the variants of `pub enum <name>` in `text`.
fn enum_variants(text: &str, name: &str) -> Vec<String> {
    let body = text.split(&format!("pub enum {name} {{")).nth(1).unwrap().split("\n}").next().unwrap();
    let mut out = Vec::new();
    let mut depth = 0;
    for line in body.lines() {
        let t = line.trim();
        if depth == 0 && t.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            let ident: String = t.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            let mut snake = String::new();
            for (i, c) in ident.chars().enumerate() {
                if c.is_ascii_uppercase() && i > 0 {
                    snake.push('_');
                }
                snake.push(c.to_ascii_lowercase());
            }
            out.push(snake);
        }
        depth += t.matches('{').count() as i32 - t.matches('}').count() as i32;
    }
    out
}

#[test]
fn shipped_skill_names_every_refusal_and_error_kind() {
    // skills/moncontrol/SKILL.md tells agents how to react to each CLI outcome; it must not drift.
    let skill = read(&root().join("skills/moncontrol/SKILL.md"));
    let refusals = enum_variants(&read(&crate_dir("moncontrol-protocol").join("src/plan.rs")), "Refusal");
    assert!(refusals.len() >= 15, "parsed too few Refusal variants: {refusals:?}");
    // Internal or self-explanatory refusals the skill covers generically ("report and stop").
    const GENERIC: [&str; 2] = ["unknown_setting", "codec"];
    let missing: Vec<_> =
        refusals.iter().filter(|r| !GENERIC.contains(&r.as_str()) && !skill.contains(&format!("`{r}`"))).collect();
    assert!(missing.is_empty(), "skills/moncontrol/SKILL.md doesn't say how to handle refusal codes {missing:?}");

    let output = [
        ("moncontrol-cli", "args"),
        ("moncontrol-cli", "commands"),
        ("moncontrol-cli", "output"),
        ("moncontrol-ipc", "wire"),
        ("moncontrol-daemon", "boundary"),
        ("moncontrol-daemon", "probe"),
    ]
    .map(|(krate, module)| {
        read(&crate_dir(krate).join(format!("src/{module}.rs"))).split("#[cfg(test)]").next().unwrap().to_owned()
    })
    .join("\n");
    let mut kinds = Vec::new();
    for marker in [
        "::runtime(",
        "::usage(",
        "kind: ",
        "DaemonError::",
        "PlanExecResult::Mismatch => (",
        "PlanExecResult::Unverifiable => (",
    ] {
        for rest in output.split(marker).skip(1) {
            let rest = if marker == "DaemonError::" {
                let Some((_, rhs)) = rest.lines().next().unwrap().split_once("=>") else { continue };
                rhs
            } else {
                rest
            };
            if let Some(kind) = rest.trim_start().strip_prefix('"').and_then(|r| r.split('"').next())
                && kind.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            {
                kinds.push(kind);
            }
        }
    }
    kinds.sort();
    kinds.dedup();
    assert!(kinds.len() >= 8, "parsed too few CLI error kinds: {kinds:?}");
    let missing: Vec<_> = kinds
        .iter()
        .filter(|k| **k != "refusal" && !skill.contains(&format!("`{k}`")) && !skill.contains(&format!("\"{k}\"")))
        .collect();
    assert!(missing.is_empty(), "skills/moncontrol/SKILL.md doesn't name CLI error kinds {missing:?}");
}

#[test]
fn cli_dependency_tree_stays_free_of_device_code() {
    for name in ["moncontrol-cli", "moncontrol-ipc", "moncontrol-runtime"] {
        let manifest = read(&crate_dir(name).join("Cargo.toml"));
        for forbidden in ["moncontrol-hid", "moncontrol-daemon", "moncontrol-protocol", "hidapi"] {
            assert!(!manifest.contains(forbidden), "{name} depends on {forbidden}");
        }
    }
}
