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
fn udev_rules_cover_every_registered_model() {
    for model in MODELS {
        let vid = format!(r#"ATTRS{{idVendor}}=="{:04x}""#, model.usb_vid);
        let pid = format!(r#"ATTRS{{idProduct}}=="{:04x}""#, model.usb_pid);
        assert!(
            UDEV_RULES.lines().filter(|line| !line.trim_start().starts_with('#')).any(|line| {
                line.contains(r#"SUBSYSTEM=="hidraw""#)
                    && line.contains(&vid)
                    && line.contains(&pid)
                    && line.contains(r#"TAG+="uaccess""#)
            }),
            "missing active uaccess hidraw rule for {}",
            model.key
        );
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
            assert!(
                prefix < 73,
                "{path}: {filename} must run before 73-seat-late.rules applies uaccess ACLs"
            );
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

#[test]
fn linux_desktop_entry_matches_nsh_metadata() {
    let nsh: Value = serde_json::from_str(NSH).unwrap();
    let entry = |key: &str| {
        DESKTOP.lines().find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name == key).then_some(value)
        }).unwrap_or_else(|| panic!("missing desktop entry {key}"))
    };
    assert!(DESKTOP.starts_with("[Desktop Entry]\n"));
    assert_eq!(entry("Type"), "Application");
    assert_eq!(entry("Name"), nsh["name"].as_str().unwrap());
    assert_eq!(entry("Exec"), nsh["name"].as_str().unwrap());
    assert_eq!(entry("Icon"), nsh["id"].as_str().unwrap());
    assert_eq!(entry("StartupWMClass"), nsh["id"].as_str().unwrap());
    assert_eq!(entry("Terminal"), "false");
}
