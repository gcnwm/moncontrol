//! Model-independent description of a setting catalog.
//!
//! Each supported model publishes a static `&[SettingInfo]` (see [`crate::model::ModelId::catalog`]).
//! Only catalogued settings can be read or written through this crate's high-level API.

use serde::Serialize;

/// How a setting change can affect the user.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Picture/OSD preference; fully reversible, no side effects on other settings.
    Safe,
    /// Reversible, but the app's interlock rules change *other* settings (e.g. clears
    /// Adaptive-Sync) or the screen briefly blanks/re-syncs. Requires explicit confirmation.
    SideEffects,
    /// Can disconnect video/control, cut USB-C power, lock the PC, or is untested on this
    /// unit. Never writable through the API.
    Blocked,
}

/// How strongly the value domain is backed by evidence.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    /// Every allowed value was observed on this device after a UI change.
    AllValuesObserved,
    /// End points observed; intermediate values inferred from UI list/slider.
    EndpointsObserved,
    /// Domain taken from the app UI; only some values were observed on the device.
    UiDomain,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Domain {
    /// Read-only number without an established option list or range.
    Numeric,
    Bool,
    /// Inclusive integer range in *protocol* units.
    Range {
        min: i32,
        max: i32,
    },
    /// Enumerated protocol values with UI labels.
    Enum {
        options: &'static [(i32, &'static str)],
    },
    /// 4-digit decimal screen position (0..=9999 encodable); `max` is the safety limit.
    Position {
        max: i32,
    },
    /// 0..=255 colour channel (3-digit decimal).
    Color,
}

impl Domain {
    pub fn contains(&self, v: i32) -> bool {
        match *self {
            Domain::Numeric => false,
            Domain::Bool => v == 0 || v == 1,
            Domain::Range { min, max } => (min..=max).contains(&v),
            Domain::Enum { options } => options.iter().any(|(x, _)| *x == v),
            Domain::Position { max } => (0..=max).contains(&v),
            Domain::Color => (0..=255).contains(&v),
        }
    }
}

/// One catalogued setting of a model.
#[derive(Debug, Clone, Serialize)]
pub struct SettingInfo {
    /// Stable API identifier, shared across models when the meaning is the same.
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub domain: Domain,
    pub risk: Risk,
    pub evidence: Evidence,
    /// Protocol value = UI level - `ui_offset` (OLED care levels are 1-based in the UI).
    pub ui_offset: i32,
    /// Human-readable side effects, shown before confirming a write.
    pub notes: &'static str,
}

/// Snapshot view of one setting for the API / UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingView {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub value: i32,
    /// Value as shown in the MSI UI (e.g. OLED-care levels are 1-based).
    pub ui_value: i32,
    pub available: bool,
    pub writable: bool,
    pub risk: Risk,
    pub domain: Domain,
    pub notes: &'static str,
}
