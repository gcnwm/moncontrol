//! Internal HID backend abstraction so CLI flows can be tested with fake devices.

use moncontrol_hid::{Applied, DeviceInfo, HidError, Monitor};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::Plan;

pub trait CliBackend {
    type Monitor: CliMonitor;
    fn list(&self) -> Result<Vec<DeviceInfo>, HidError>;
    fn open(&self, path: &str) -> Result<Self::Monitor, HidError>;
}

pub trait CliMonitor {
    fn model(&self) -> ModelId;
    fn read_stable(&self) -> Result<(Vec<u8>, Vec<u8>), HidError>;
    fn read_hdr(&self) -> Result<bool, HidError>;
    fn apply(&self, plan: &Plan) -> Result<Applied, HidError>;
}

pub struct HidBackend;

pub struct HidMonitor(Monitor);

impl CliBackend for HidBackend {
    type Monitor = HidMonitor;

    fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
        moncontrol_hid::list()
    }

    fn open(&self, path: &str) -> Result<Self::Monitor, HidError> {
        Monitor::open(Some(path)).map(HidMonitor)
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
}
