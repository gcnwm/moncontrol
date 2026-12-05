//! Runs the app directly on the machine's native backend (`cargo run -p moncontrol-app`).

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> std::process::ExitCode {
    env_logger::init();
    let demo = moncontrol_app::device::is_demo_mode();
    if !demo && moncontrol_app::device::try_activate_existing_default() {
        return std::process::ExitCode::SUCCESS;
    }
    // Demo launches bypass ownership, so they must never open the installed app's storage.
    let app_id = if demo {
        "dev.zois.moncontrol.demo"
    } else {
        "dev.zois.moncontrol"
    };
    let root = platform::Root::of::<moncontrol_app::App>()
        .tokens(
            nsh_base::Theme::from_json(include_str!("../theme.json"))
                .expect("theme.json")
                .into_tokens(),
        )
        .app_id(app_id)
        .application_json("{\"quitMode\":\"explicit\"}");
    let code = platform::run_app(
        platform::AppSource::Rust(root),
        platform::AppOptions {
            title: "MonControl".to_owned(),
            app_id: app_id.to_owned(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            single_instance: !demo,
            size: (960, 680),
            // Open at login (Preferences). Demo launches are not the installed app.
            login_item: !demo,
            ..Default::default()
        },
    );
    #[cfg(target_os = "linux")]
    {
        std::process::ExitCode::from(u8::from(code))
    }
    #[cfg(not(target_os = "linux"))]
    {
        code
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("MonControl runs on macOS, Windows and Linux.");
