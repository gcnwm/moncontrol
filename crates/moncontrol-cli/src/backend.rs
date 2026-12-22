//! Internal HID backend abstraction so CLI flows can be tested with fake devices.

use moncontrol_hid::{Applied, DeviceInfo, HidError, Monitor, MonitorTx, ProbeBatch, ProbeCandidate};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::Plan;

pub trait CliBackend {
    type Monitor: CliMonitor;
    fn list(&self) -> Result<Vec<DeviceInfo>, HidError>;
    fn open(&self, path: &str) -> Result<Self::Monitor, HidError>;
    fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, HidError>;
    fn probe(&self, path: &str, ids: &[u16], pause: bool) -> Result<ProbeBatch, HidError>;
}

/// Operations executed under a single cross-process HID transaction guard.
pub trait CliMonitorTx {
    fn model(&self) -> ModelId;
    fn read_stable(&self) -> Result<(Vec<u8>, Vec<u8>), HidError>;
    fn read_hdr(&self) -> Result<bool, HidError>;
    fn apply(&self, plan: &Plan) -> Result<Applied, HidError>;
}

pub trait CliMonitor {
    fn model(&self) -> ModelId;
    fn read_stable(&self) -> Result<(Vec<u8>, Vec<u8>), HidError>;
    fn read_hdr(&self) -> Result<bool, HidError>;
    #[allow(dead_code)]
    fn apply(&self, plan: &Plan) -> Result<Applied, HidError>;

    /// Run `f` atomically under one cross-process HID transaction lock on this opened handle.
    fn transaction<R>(
        &self,
        f: impl FnOnce(&dyn CliMonitorTx) -> Result<R, HidError>,
    ) -> Result<R, HidError>;
}

pub struct HidBackend;

pub struct HidMonitor(Monitor);

struct HidMonitorTx<'a>(&'a MonitorTx<'a>);

impl CliMonitorTx for HidMonitorTx<'_> {
    fn model(&self) -> ModelId {
        self.0.model()
    }

    fn read_stable(&self) -> Result<(Vec<u8>, Vec<u8>), HidError> {
        let (v, s) = self.0.read_stable()?;
        Ok((v.to_vec(), s.to_vec()))
    }

    fn read_hdr(&self) -> Result<bool, HidError> {
        self.0.read_hdr()
    }

    fn apply(&self, plan: &Plan) -> Result<Applied, HidError> {
        self.0.apply(plan)
    }
}

impl CliBackend for HidBackend {
    type Monitor = HidMonitor;

    fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
        moncontrol_hid::list()
    }

    fn open(&self, path: &str) -> Result<Self::Monitor, HidError> {
        Monitor::open(Some(path)).map(HidMonitor)
    }

    fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, HidError> {
        moncontrol_hid::probe_candidates()
    }

    fn probe(&self, path: &str, ids: &[u16], pause: bool) -> Result<ProbeBatch, HidError> {
        moncontrol_hid::probe(path, ids, pause)
    }
}

impl CliMonitor for HidMonitor {
    fn model(&self) -> ModelId {
        self.0.model
    }

    fn read_stable(&self) -> Result<(Vec<u8>, Vec<u8>), HidError> {
        let (v, s) = self.0.read_stable()?;
        Ok((v.to_vec(), s.to_vec()))
    }

    fn read_hdr(&self) -> Result<bool, HidError> {
        self.0.read_hdr()
    }

    fn apply(&self, plan: &Plan) -> Result<Applied, HidError> {
        self.0.apply(plan)
    }

    fn transaction<R>(
        &self,
        f: impl FnOnce(&dyn CliMonitorTx) -> Result<R, HidError>,
    ) -> Result<R, HidError> {
        self.0.transaction(|tx| f(&HidMonitorTx(tx)))
    }
}
