use moncontrol_daemon::{DaemonConfig, IpcEndpoint};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct TestEndpoint {
    pub dir: PathBuf,
    pub endpoint: IpcEndpoint,
}

impl TestEndpoint {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let dir =
            root.join("target").join(format!("si-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst),));
        #[cfg(unix)]
        let endpoint = IpcEndpoint::unix_socket(dir.join("s"));
        #[cfg(windows)]
        let endpoint = IpcEndpoint::named_pipe(format!(
            r"\\.\pipe\moncontrol-si-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst),
        ));
        Self { dir, endpoint }
    }

    pub fn config(&self) -> DaemonConfig {
        DaemonConfig { endpoint: Some(self.endpoint.clone()), ..DaemonConfig::default() }
    }
}

impl Drop for TestEndpoint {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
