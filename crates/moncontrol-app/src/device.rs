//! The device layer: every call is blocking and runs inside `blocking(..)`. Writes always go
//! through the protocol crate's planners (`ModelId::plan_set` / `plan_switch_mode`) and are
//! verified by re-reading; there is no byte-level path.

use moncontrol_hid::{HidError, Monitor};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Context, Refusal};
use moncontrol_protocol::profiles::ModeProfile;
use std::sync::{mpsc, Arc, LazyLock, Mutex, RwLock};

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceRead {
    pub model: ModelId,
    pub values: Vec<u8>,
    pub status: Vec<u8>,
    pub hdr: bool,
    pub product: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WriteOutcome {
    Applied(DeviceRead),
    NoChange(DeviceRead),
    Mismatch { read: DeviceRead, offsets: Vec<usize> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeviceError {
    NotFound,
    Busy,
    Timeout,
    Unsupported,
    Hid(String),
    Refused(Refusal),
}

impl From<HidError> for DeviceError {
    fn from(e: HidError) -> Self {
        match e {
            HidError::NotFound => DeviceError::NotFound,
            HidError::Busy => DeviceError::Busy,
            HidError::Timeout { .. } => DeviceError::Timeout,
            HidError::Unsupported => DeviceError::Unsupported,
            other => DeviceError::Hid(other.to_string()),
        }
    }
}

impl From<Refusal> for DeviceError {
    fn from(r: Refusal) -> Self {
        DeviceError::Refused(r)
    }
}

pub trait DeviceBackend: Send + Sync + 'static {
    fn read(&self) -> Result<DeviceRead, DeviceError>;
    fn set(&self, id: &str, value: i32, confirm: bool) -> Result<WriteOutcome, DeviceError>;
    fn switch_mode(&self, target: &ModeProfile, confirm: bool) -> Result<WriteOutcome, DeviceError>;
    fn panel_protect(&self) -> Result<(), DeviceError>;
}

/// The real monitor over HID. Opens the device for every call so a reconnected or replaced
/// monitor is picked up, and so the HID handle is never held while idle.
///
/// Every call runs on one long-lived thread: on macOS hidapi schedules its IOHIDManager on
/// the run loop of the thread that first initialised it, and later enumerations from any
/// other thread trap in CoreFoundation once that thread is gone (observed 2026-11-14 with
/// tokio's rotating blocking threads).
pub struct HidBackend;

type Job = Box<dyn FnOnce() + Send>;

/// The HID thread's queue; the thread starts with the first call.
static HID_WORKER: LazyLock<Mutex<mpsc::Sender<Job>>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("hid".into())
        .spawn(move || {
            for job in rx {
                // A panicking job must not take the HID thread down with it.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        })
        .expect("spawn the HID thread");
    Mutex::new(tx)
});

fn on_hid_thread<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Result<R, DeviceError> {
    let (tx, rx) = mpsc::sync_channel(1);
    let job: Job = Box::new(move || {
        let _ = tx.send(f());
    });
    HID_WORKER.lock().expect("HID worker lock").send(job).map_err(|_| DeviceError::Hid("HID thread stopped".into()))?;
    rx.recv().map_err(|_| DeviceError::Hid("HID call panicked".into()))
}

fn read_all(m: &Monitor) -> Result<DeviceRead, DeviceError> {
    let (values, status) = m.read_stable()?;
    let hdr = m.read_hdr()?;
    Ok(DeviceRead { model: m.model, values: values.to_vec(), status: status.to_vec(), hdr, product: m.info.product.clone() })
}

fn outcome(m: &Monitor, plan: &moncontrol_protocol::Plan) -> Result<WriteOutcome, DeviceError> {
    let applied = m.apply(plan)?;
    let hdr = m.read_hdr()?;
    let read = DeviceRead { model: m.model, values: applied.values, status: applied.status, hdr, product: m.info.product.clone() };
    Ok(if !applied.mismatched.is_empty() {
        WriteOutcome::Mismatch { read, offsets: applied.mismatched }
    } else if plan.wire_changes.is_empty() {
        WriteOutcome::NoChange(read)
    } else {
        WriteOutcome::Applied(read)
    })
}

impl DeviceBackend for HidBackend {
    fn read(&self) -> Result<DeviceRead, DeviceError> {
        on_hid_thread(|| read_all(&Monitor::open(None)?))?
    }

    fn set(&self, id: &str, value: i32, confirm: bool) -> Result<WriteOutcome, DeviceError> {
        let id = id.to_string();
        on_hid_thread(move || {
            let m = Monitor::open(None)?;
            let (values, status) = m.read_stable()?;
            let ctx = Context { hdr_active: Some(m.read_hdr()?) };
            let plan = m.model.plan_set(&values, &status, ctx, &id, value, confirm)?;
            outcome(&m, &plan)
        })?
    }

    fn switch_mode(&self, target: &ModeProfile, confirm: bool) -> Result<WriteOutcome, DeviceError> {
        let target = target.clone();
        on_hid_thread(move || {
            let m = Monitor::open(None)?;
            let (values, status) = m.read_stable()?;
            let ctx = Context { hdr_active: Some(m.read_hdr()?) };
            let plan = m.model.plan_switch_mode(&values, &status, ctx, &target, confirm)?;
            outcome(&m, &plan)
        })?
    }

    fn panel_protect(&self) -> Result<(), DeviceError> {
        on_hid_thread(|| {
            let m = Monitor::open(None)?;
            let ack = m.panel_protect_short()?;
            log::info!("panel protect sent; first input report: {ack:02X?}");
            Ok(())
        })?
    }
}

static BACKEND: RwLock<Option<Arc<dyn DeviceBackend>>> = RwLock::new(None);

/// Replace the device backend for the whole process (tests use a fake one).
pub fn set_backend(backend: Arc<dyn DeviceBackend>) {
    *BACKEND.write().expect("backend lock") = Some(backend);
}

/// The backend in use: the one set with [`set_backend`], else [`HidBackend`].
pub fn backend() -> Arc<dyn DeviceBackend> {
    if let Some(b) = BACKEND.read().expect("backend lock").as_ref() {
        return b.clone();
    }
    let mut slot = BACKEND.write().expect("backend lock");
    slot.get_or_insert_with(|| Arc::new(HidBackend)).clone()
}
