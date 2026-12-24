use moncontrol_protocol::MODELS;
use serde_json::Value;

const UDEV_RULES: &str = include_str!("../../../packaging/linux/70-moncontrol.rules");
const DESKTOP: &str = include_str!("../../../packaging/linux/dev.zois.moncontrol.desktop");
const NSH: &str = include_str!("../nsh.json");

#[test]
fn packaging_pins_unix_payloads_to_lf() {
    let attributes = include_str!("../../../.gitattributes");
    for pattern in ["/scripts/*.sh", "/packaging/linux/*"] {
        assert!(
            attributes.lines().any(|line| line.split_whitespace().eq([pattern, "text", "eol=lf"])),
            "{pattern} must stay LF even with core.autocrlf=true"
        );
    }
}

#[test]
fn native_windows_packager_is_shipped() {
    let script = include_str!("../../../scripts/package.ps1");
    assert!(!script.is_empty(), "ship the native Windows packager");
}

/// Open at login writes a `Run` value named by the app id; the uninstaller removes it, but only when
/// it starts this installation's executable.
#[test]
fn windows_uninstaller_removes_only_its_own_login_item() {
    let iss = include_str!("../../../packaging/windows/moncontrol.iss.in");
    let body = iss.split("procedure RemoveLoginItem;").nth(1).expect("RemoveLoginItem").split("\nend;").next().unwrap();
    let guard = body.find("ExpandConstant('{app}\\@NAME@.exe')").expect("compares with this install's exe");
    let delete = body.find("RegDeleteValue(HKCU, RunKey, '@ID@')").expect("deletes the Run value");
    assert!(guard < delete, "the path check comes before the delete");
    let uninstall = iss.split("procedure CurUninstallStepChanged").nth(1).expect("uninstall step");
    let call = uninstall.find("RemoveLoginItem;").expect("uninstall removes the login item");
    let path_exit = uninstall.find("'PathEntry', Entry) then Exit;").expect("PATH cleanup");
    assert!(call < path_exit, "login item cleanup must not depend on the CLI PATH task");
}

#[test]
fn udev_rules_cover_every_registered_usb_id() {
    let pairs: std::collections::BTreeSet<_> =
        MODELS.iter().flat_map(|model| model.usb_ids).map(|id| (id.vid, id.pid)).collect();
    let active: Vec<_> =
        UDEV_RULES.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).collect();
    assert_eq!(active.len(), pairs.len(), "one active rule per registered USB ID");
    let rule_for = |vid: u16, pid: u16| {
        format!(
            r#"SUBSYSTEM=="hidraw", ATTRS{{idVendor}}=="{vid:04x}", ATTRS{{idProduct}}=="{pid:04x}", TAG+="uaccess""#
        )
    };
    for (vid, pid) in pairs {
        let rule = rule_for(vid, pid);
        assert!(active.contains(&rule.as_str()), "missing active rule: {rule}");
    }
    for (vid, pid) in [(0x0416, 0x5020), (0x1038, 0x1126)] {
        let rule = rule_for(vid, pid);
        assert!(!active.contains(&rule.as_str()), "unexpected non-MSI rule: {rule}");
    }
    assert!(!UDEV_RULES.contains("MODE="), "do not grant world-writable HID access");
}

#[test]
fn udev_rule_references_run_before_seat_late() {
    for (path, contents) in [
        ("scripts/package.sh", include_str!("../../../scripts/package.sh")),
        ("packaging/linux/AppRun", include_str!("../../../packaging/linux/AppRun")),
        ("packaging/linux/README-udev.txt", include_str!("../../../packaging/linux/README-udev.txt")),
    ] {
        let filenames: Vec<_> = contents
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.'))
            .filter(|name| name.ends_with("-moncontrol.rules"))
            .collect();
        assert!(!filenames.is_empty(), "{path} must reference the bundled udev rule");
        for filename in filenames {
            let prefix: u32 = filename
                .split_once('-')
                .expect("udev rule filename must have a prefix")
                .0
                .parse()
                .expect("udev rule filename must have a numeric prefix");
            assert!(prefix < 73, "{path}: {filename} must run before 73-seat-late.rules applies uaccess ACLs");
        }
    }
}

fn package_version(manifest: &str) -> &str {
    let package = manifest.split("[package]").nth(1).expect("package section");
    package
        .split("\n[")
        .next()
        .unwrap()
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == "version").then(|| value.trim().trim_matches('"'))
        })
        .expect("explicit package version")
}

#[test]
fn package_versions_match_across_manifests() {
    let nsh: Value = serde_json::from_str(NSH).unwrap();
    let version = nsh["version"].as_str().unwrap();
    assert_eq!(version, package_version(include_str!("../Cargo.toml")));
    assert_eq!(version, package_version(include_str!("../../moncontrol-cli/Cargo.toml")));
    assert!(nsh["build"].as_u64().is_some_and(|build| build > 0));
}

/// Inno's `VersionInfoVersion` takes only numbers, so a dev version's `-dev.N` must stay out of it.
#[test]
fn windows_file_version_is_numeric() {
    let iss = include_str!("../../../packaging/windows/moncontrol.iss.in");
    assert!(iss.lines().any(|line| line == "VersionInfoVersion=@CORE_VERSION@.@BUILD@"));
    assert!(iss.lines().any(|line| line == "AppVersion=@VERSION@"));
    let script = include_str!("../../../scripts/package.ps1");
    assert!(script.contains("Replace('@CORE_VERSION@', $coreVersion)"));
}

/// NSH's Windows updater replaces every top-level entry of the app's directory, so the installer
/// must not let the user pick a shared one.
#[test]
fn windows_installs_into_a_directory_of_its_own() {
    let iss = include_str!("../../../packaging/windows/moncontrol.iss.in");
    assert!(iss.lines().any(|line| line == r"DefaultDirName={localappdata}\Programs\@NAME@"));
    assert!(iss.lines().any(|line| line == "DisableDirPage=yes"));
}

/// PowerShell names are case-insensitive: `$build = ...nsh.json` overwrites the `-Build`
/// parameter, so the script must read it first.
#[test]
fn windows_build_override_is_read_before_nsh_json() {
    let script = include_str!("../../../scripts/package.ps1");
    let saved = script.find("$buildOverride = $Build").expect("saves -Build");
    let metadata = script.find("$build = [string]$metadata.build").expect("reads nsh.json's build");
    assert!(saved < metadata, "-Build must be saved before $build is assigned");
    assert!(script.contains("$build = $buildOverride"));
}

#[cfg(unix)]
mod release {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn text(output: &Output) -> String {
        format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
    }

    fn package(args: &[&str]) -> Output {
        Command::new("bash")
            .arg(root().join("scripts/package.sh"))
            .args(["macos", "--dry-run"])
            .args(args)
            .output()
            .unwrap()
    }

    #[test]
    fn dev_packages_follow_the_dev_channel_with_a_dev_version() {
        let out = package(&["--channel", "dev", "--app-version", "0.1.1-dev.3", "--build", "3"]);
        let log = text(&out);
        assert!(out.status.success(), "{log}");
        assert!(
            log.contains(
                "env MONCONTROL_UPDATE_CHANNEL=dev nsh package --target macos --app-version 0.1.1-dev.3 --build 3"
            ),
            "{log}"
        );
        assert!(log.contains("tar -C") && log.contains("/MonControl-0.1.1-dev.3-macos-"), "{log}");
        for args in
            [&["--channel", "dev"][..], &["--channel", "dev", "--app-version", "0.1.1"], &["--app-version", "9.9.9"]]
        {
            let out = package(args);
            assert!(!out.status.success(), "{args:?} must be refused: {}", text(&out));
        }
    }

    #[test]
    fn stable_packages_clear_the_channel_and_keep_nsh_json_version() {
        let out = package(&[]);
        let log = text(&out);
        assert!(out.status.success(), "{log}");
        let nsh: serde_json::Value = serde_json::from_str(super::NSH).unwrap();
        let version = nsh["version"].as_str().unwrap();
        assert!(
            log.contains(&format!(
                "env MONCONTROL_UPDATE_CHANNEL= nsh package --target macos --app-version {version} "
            )),
            "{log}"
        );
        assert!(log.lines().any(|line| line.contains("nsh package") && line.contains("--sign -")), "{log}");
        assert!(log.contains(&format!("/MonControl-{version}-macos-")), "{log}");
    }

    #[test]
    fn notarized_packages_are_checked_before_the_update_archive() {
        let notary = ["--notarize", "--notary-profile", "p", "--notary-keychain", "/k"];
        let out = package(&[&["--sign-identity", "ID"][..], &notary].concat());
        let log = text(&out);
        assert!(out.status.success(), "{log}");
        let at = |what: &str| log.find(what).unwrap_or_else(|| panic!("no `{what}` in {log}"));
        assert!(log.contains("--options runtime --timestamp --sign ID"), "{log}");
        assert!(log.contains("--keychain-profile p --keychain /k --wait"), "{log}");
        assert!(at("notarytool submit") < at("stapler staple"));
        assert!(at("stapler validate") < at("spctl --assess") && at("spctl --assess") < at("tar -C"));
        // Never notarize an ad-hoc signature, and never ignore a notary option.
        for args in [&notary[..], &["--notary-keychain", "/k"], &["--sign-identity", "ID", "--notarize"]] {
            let out = package(args);
            assert!(!out.status.success(), "{args:?} must be refused: {}", text(&out));
        }
    }

    /// Only the paths that stop before touching a keychain.
    #[test]
    fn signing_secrets_are_all_or_nothing_and_a_stable_release_needs_them() {
        const SECRETS: [&str; 5] = [
            "MACOS_CERTIFICATE_P12",
            "MACOS_CERTIFICATE_PASSWORD",
            "MACOS_NOTARY_KEY",
            "MACOS_NOTARY_KEY_ID",
            "MACOS_NOTARY_ISSUER_ID",
        ];
        let run = |channel: &str, set: &[&str], actions: &str| {
            let mut command = Command::new("bash");
            command.arg(root().join("scripts/macos-signing-keychain.sh")).arg(channel);
            command.env("GITHUB_ACTIONS", actions).env("RUNNER_TEMP", std::env::temp_dir());
            for name in SECRETS {
                command.env(name, if set.contains(&name) { "x" } else { "" });
            }
            command.output().unwrap()
        };
        let out = run("dev", &[], "true");
        assert!(out.status.success() && out.stdout.is_empty(), "{}", text(&out));
        assert!(!run("stable", &[], "true").status.success(), "a stable release must be signed");
        for missing in SECRETS {
            let set: Vec<_> = SECRETS.into_iter().filter(|name| *name != missing).collect();
            let out = run("dev", &set, "true");
            assert!(!out.status.success() && text(&out).contains(missing), "{}", text(&out));
        }
        assert!(!run("dev", &[], "").status.success(), "it must not touch a developer's keychains");
        let workflow = include_str!("../../../.github/workflows/release.yml");
        for name in SECRETS {
            assert!(workflow.contains(&format!("{name}: ${{{{ secrets.{name} }}}}")), "release.yml must pass {name}");
        }
    }

    /// CI runs the scripts directly, so git must record them as executable (checkouts with
    /// `core.fileMode=false` don't record a `chmod`).
    #[test]
    fn shell_scripts_are_executable_in_git() {
        let out = Command::new("git")
            .current_dir(root())
            .args(["ls-files", "-s", "--", "scripts/*.sh", ".githooks/*"])
            .output()
            .unwrap();
        let listing = String::from_utf8(out.stdout).unwrap();
        assert!(listing.contains("scripts/release-version.sh"), "{listing}");
        assert!(listing.contains(".githooks/pre-commit"), "{listing}");
        for line in listing.lines() {
            assert!(line.starts_with("100755 "), "not executable in git: {line} (git update-index --chmod=+x)");
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "tag.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", text(&out));
    }

    fn version(dir: &Path, reference: &str) -> Result<String, String> {
        let out = Command::new("bash").arg(dir.join("scripts/release-version.sh")).arg(reference).output().unwrap();
        if out.status.success() { Ok(String::from_utf8(out.stdout).unwrap()) } else { Err(text(&out)) }
    }

    #[test]
    fn dev_versions_sort_above_the_release_they_follow() {
        let dir = std::env::temp_dir().join(format!("moncontrol-release-version-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::create_dir_all(dir.join("crates/moncontrol-app")).unwrap();
        std::fs::copy(root().join("scripts/release-version.sh"), dir.join("scripts/release-version.sh")).unwrap();
        std::fs::write(dir.join("crates/moncontrol-app/nsh.json"), "{\n  \"version\": \"0.3.0\",\n  \"build\": 1\n}\n")
            .unwrap();
        git(&dir, &["init", "-q"]);
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "one"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "two"]);

        assert_eq!(version(&dir, "refs/heads/main").unwrap(), "channel=dev\nversion=0.3.0-dev.2\nbuild=2\ntag=dev\n");
        assert_eq!(version(&dir, "refs/tags/v0.3.0").unwrap(), "channel=stable\nversion=0.3.0\nbuild=2\ntag=v0.3.0\n");
        assert!(version(&dir, "refs/tags/v0.3.1").unwrap_err().contains("does not match"));
        assert!(version(&dir, "refs/heads/feature").is_err());

        git(&dir, &["tag", "v0.3.0"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "three"]);
        assert_eq!(version(&dir, "refs/heads/main").unwrap(), "channel=dev\nversion=0.3.1-dev.3\nbuild=3\ntag=dev\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn linux_desktop_entry_matches_nsh_metadata() {
    let nsh: Value = serde_json::from_str(NSH).unwrap();
    let entry = |key: &str| {
        DESKTOP
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once('=')?;
                (name == key).then_some(value)
            })
            .unwrap_or_else(|| panic!("missing desktop entry {key}"))
    };
    assert!(DESKTOP.starts_with("[Desktop Entry]\n"));
    assert_eq!(entry("Type"), "Application");
    assert_eq!(entry("Name"), nsh["name"].as_str().unwrap());
    assert_eq!(entry("Exec"), nsh["name"].as_str().unwrap());
    assert_eq!(entry("Icon"), nsh["id"].as_str().unwrap());
    assert_eq!(entry("StartupWMClass"), nsh["id"].as_str().unwrap());
    assert_eq!(entry("Terminal"), "false");
}

/// `package.sh` / `package.ps1` fall back to these when no `--icon` is given; a missing or
/// non-square icon would only fail at release time.
#[test]
fn default_app_icons_are_square_1024_pngs() {
    for icon in [
        include_bytes!("../../../packaging/icon/app-icon-macos.png").as_slice(),
        include_bytes!("../../../packaging/icon/app-icon-square.png").as_slice(),
    ] {
        assert_eq!(&icon[..8], b"\x89PNG\r\n\x1a\n", "a PNG");
        assert_eq!(&icon[12..16], b"IHDR");
        let width = u32::from_be_bytes(icon[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(icon[20..24].try_into().unwrap());
        assert_eq!((width, height), (1024, 1024));
    }
    let sh = include_str!("../../../scripts/package.sh");
    assert!(sh.contains("packaging/icon/app-icon-macos.png") && sh.contains("packaging/icon/app-icon-square.png"));
    let ps1 = include_str!("../../../scripts/package.ps1");
    assert!(ps1.contains(r"packaging\icon\app-icon-square.png"));
}
