//! Development host for testing a checkout with the CLI. Never packaged.
use moncontrol_daemon::ipc::{IpcClient, IpcConnectError, IpcEndpoint, endpoint_override, installed_endpoint};
use moncontrol_daemon::{DaemonConfig, DaemonHost, HidTransport};
use std::error::Error;

fn check_endpoint(endpoint: &IpcEndpoint, installed: &IpcEndpoint) -> Result<(), Box<dyn Error>> {
    #[cfg(unix)]
    let same = endpoint == installed;
    #[cfg(windows)]
    let same = endpoint.to_string().eq_ignore_ascii_case(&installed.to_string());
    if same {
        return Err("choose a separate development endpoint".into());
    }
    match IpcClient::connect(installed) {
        Err(IpcConnectError::NotRunning) => Ok(()),
        Ok(_) => Err("quit the installed MonControl app before starting the development host".into()),
        Err(e) => Err(e.into()),
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let endpoint = endpoint_override().ok_or("set MONCONTROL_IPC_ENDPOINT to a separate development endpoint")?;
    check_endpoint(&endpoint, &installed_endpoint())?;
    let config = DaemonConfig { endpoint: Some(endpoint.clone()), allow_reminders: false, ..Default::default() };
    let host = DaemonHost::start(config, HidTransport::default(), |_| {})?;
    eprintln!("Listening on {endpoint} with reminders disabled. Press Enter to stop.");
    std::io::stdin().read_line(&mut String::new())?;
    host.shutdown();
    Ok(())
}

#[test]
fn refuses_installed_endpoint() {
    let installed = installed_endpoint();
    assert!(check_endpoint(&installed, &installed).is_err());
}

#[cfg(all(test, unix))]
#[test]
fn refuses_running_app() {
    let dir = std::env::temp_dir().join(format!("mc-serve-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("app");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let err = check_endpoint(&IpcEndpoint::unix_socket(dir.join("dev")), &IpcEndpoint::unix_socket(&path)).unwrap_err();
    assert!(err.to_string().contains("quit the installed"));
    drop(listener);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
