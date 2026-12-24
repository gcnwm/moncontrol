//! Experimental writes: an owner's first writes to a read-only short-command model, in
//! development builds only. One command changes one setting.
//!
//! Evidence for the frame: GI 0.1.4.11 `Nuvoton.SetCommandValue` with `NumberIn` (three decimal
//! digits after the command code), and the brightness and contrast round trips 70 -> 69 -> 70 on
//! the MPG 322UR QD-OLED X24, a combined-report model that also takes short commands. No write to a
//! model listed here was ever captured. A monitor acknowledges a change it then ignores (brightness
//! under automatic brightness did), so only the read-back tells whether a write worked.

use super::{ShortModel, uart};
use crate::{catalog::Domain, model::ModelId, plan::Refusal, short};

/// The settings an owner may try, with their `CommandType`: both easy to set back.
const SETTINGS: &[(&str, u16)] = &[("brightness", 16), ("contrast", 17)];

/// What a write reads before and after: the picture mode, HDR and both settings.
pub const GUARDS: &[u16] = &[50, 83, 16, 17];

/// Whether this build may write to read-only models: development packages
/// (`MONCONTROL_UPDATE_CHANNEL=dev`) and debug builds. Stable builds refuse in the planner.
pub const ENABLED: bool = development(cfg!(debug_assertions), option_env!("MONCONTROL_UPDATE_CHANNEL"));

const fn development(debug: bool, channel: Option<&str>) -> bool {
    debug || matches!(channel, Some(c) if matches!(c.as_bytes(), b"dev"))
}

/// One planned write. Only [`ShortModel::plan_experimental`] makes one, and the HID layer sends
/// nothing else to these models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortWrite {
    model: ShortModel,
    id: &'static str,
    command: u16,
    from: i32,
    to: i32,
}

impl ShortWrite {
    pub fn model(&self) -> ShortModel {
        self.model
    }

    pub fn from(&self) -> i32 {
        self.from
    }

    pub fn to(&self) -> i32 {
        self.to
    }

    /// `5b` + the command code + three digits + CR.
    pub fn frame(&self) -> [u8; 11] {
        let query = short::by_id(self.command).expect("a listed command").query;
        let mut frame = *b"5b00000000\r";
        frame[2..7].copy_from_slice(&query[2..7]);
        for (slot, unit) in frame[7..10].iter_mut().zip([100, 10, 1]) {
            *slot = b'0' + (self.to / unit % 10) as u8;
        }
        frame
    }

    /// The setting's value in `after`.
    pub fn read_back(&self, after: &[u8]) -> Option<i32> {
        self.model.number(after, self.command)
    }

    /// What `after` holds that this write should not have left there: the setting itself when it
    /// isn't the sent value, and every other guard that changed.
    pub fn unexpected(&self, before: &[u8], after: &[u8]) -> Vec<&'static str> {
        GUARDS
            .iter()
            .filter(|&&id| {
                if id == self.command {
                    self.read_back(after) != Some(self.to)
                } else {
                    self.model.body(before, id) != self.model.body(after, id)
                }
            })
            .map(|&id| short::by_id(id).expect("a listed command").name)
            .collect()
    }
}

/// Whether `id` can be tried on `model` in this build.
pub fn supports(model: ModelId, id: &str) -> bool {
    ENABLED && matches!(model, ModelId::Short(m) if m.reports_hdr()) && SETTINGS.iter().any(|(key, _)| *key == id)
}

impl ShortModel {
    // All three pages share Nuvoton.SetCommandValue's NumberIn path for
    // commands 16 and 17. No HDR query means the guard can never pass.
    fn reports_hdr(self) -> bool {
        self.ranges().iter().any(|(_, ids)| ids.contains(&83))
    }

    fn number(self, values: &[u8], command: u16) -> Option<i32> {
        match self.value(values, command)? {
            short::ShortValue::Number(n) => Some(n),
            _ => None,
        }
    }

    /// Plan setting `id` to `value` from fresh `values` ([`GUARDS`] at least; unread settings are
    /// silent). `from_mode` is the picture mode the user saw. HDR must be reported off: what these
    /// models do with the settings in HDR is unknown.
    pub fn plan_experimental(
        self,
        values: &[u8],
        id: &str,
        value: i32,
        from_mode: &str,
    ) -> Result<ShortWrite, Refusal> {
        self.plan_experimental_in(ENABLED, values, id, value, from_mode)
    }

    fn plan_experimental_in(
        self,
        enabled: bool,
        values: &[u8],
        id: &str,
        value: i32,
        from_mode: &str,
    ) -> Result<ShortWrite, Refusal> {
        let model = ModelId::Short(self);
        if !enabled || !self.reports_hdr() {
            return Err(Refusal::ReadOnlyModel { model });
        }
        self.validate(values).map_err(|e| Refusal::Codec { message: e.to_string() })?;
        let info =
            self.catalog().iter().find(|s| s.id == id).ok_or_else(|| Refusal::UnknownSetting { id: id.to_owned() })?;
        let Some(&(id, command)) = SETTINGS.iter().find(|(key, _)| *key == id) else {
            return Err(Refusal::Blocked { id: info.id, reason: "not open to experimental writes" });
        };
        if !matches!(info.domain, Domain::Range { min, max } if (min..=max).contains(&value)) {
            return Err(Refusal::OutOfDomain { id, value });
        }
        if uart(values).is_none() {
            return Err(Refusal::NotAvailable { id });
        }
        match self.hdr(values) {
            Some(false) => {}
            Some(true) => return Err(Refusal::NotAvailableInHdr { id }),
            None => return Err(Refusal::HdrUnknown),
        }
        let mode = self.mode(values).ok_or(Refusal::StartingModeUnknown)?;
        if mode != from_mode {
            let expected = self.picture_modes().iter().copied().find(|m| *m == from_mode);
            return Err(expected.map_or(Refusal::StartingModeUnknown, |expected| Refusal::ModeChanged {
                expected,
                found: Some(mode),
            }));
        }
        let from = self.number(values, command).ok_or(Refusal::NotAvailable { id })?;
        Ok(ShortWrite { model: self, id, command, from, to: value })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: ShortModel = ShortModel::Mpg271qrx;

    /// UART 21, User mode, SDR, brightness and contrast 70; `edit` replaces answers, "" silences.
    fn values(edit: &[(u16, &[u8; 3])]) -> Vec<u8> {
        let mut out = b"5b00150V21\r".to_vec();
        for &id in MODEL.reads(Some(21)) {
            let known: Option<&[u8; 3]> = match id {
                16 | 17 => Some(b"070"),
                50 | 83 => Some(b"000"),
                _ => None,
            };
            match edit.iter().find(|(e, _)| *e == id).map(|(_, v)| *v).or(known) {
                Some(v) if v != b"---" => {
                    out.extend(b"5b");
                    out.extend(&short::by_id(id).unwrap().query[2..7]);
                    out.extend(v);
                    out.push(b'\r');
                }
                _ => out.extend([0; 11]),
            }
        }
        out
    }

    fn plan(values: &[u8], id: &str, value: i32) -> Result<ShortWrite, Refusal> {
        MODEL.plan_experimental_in(true, values, id, value, "user")
    }

    /// `research/data/value-encoding-samples.json` (GI's own `SetCommandValue`) and the captured writes.
    #[test]
    fn frames_match_gi() {
        for (id, value, want) in [
            ("brightness", 0, b"5b00400000\r"),
            ("brightness", 9, b"5b00400009\r"),
            ("brightness", 69, b"5b00400069\r"),
            ("brightness", 100, b"5b00400100\r"),
            ("contrast", 25, b"5b00410025\r"),
            ("contrast", 69, b"5b00410069\r"),
        ] {
            let write = plan(&values(&[]), id, value).unwrap();
            assert_eq!(&write.frame(), want);
            assert_eq!((write.from(), write.to()), (70, value));
        }
    }

    #[test]
    fn stable_builds_refuse_and_development_builds_are_the_dev_channel_or_debug() {
        let refused = MODEL.plan_experimental_in(false, &values(&[]), "brightness", 60, "user");
        assert_eq!(refused, Err(Refusal::ReadOnlyModel { model: ModelId::Short(MODEL) }));
        assert!(!development(false, None) && !development(false, Some("")) && !development(false, Some("stable")));
        assert!(development(false, Some("dev")) && development(true, None));
    }

    #[test]
    fn only_brightness_and_contrast_in_range_are_planned() {
        for s in MODEL.catalog() {
            let open = matches!(s.id, "brightness" | "contrast");
            assert_eq!(plan(&values(&[]), s.id, 1).is_ok(), open, "{}", s.id);
            assert_eq!(supports(ModelId::Short(MODEL), s.id), open, "{}", s.id);
        }
        for value in [-1, 101, 255, i32::MIN, i32::MAX] {
            assert_eq!(plan(&values(&[]), "brightness", value), Err(Refusal::OutOfDomain { id: "brightness", value }));
        }
        assert!(matches!(plan(&values(&[]), "nothing", 1), Err(Refusal::UnknownSetting { .. })));
        for model in crate::model::MODELS.iter().filter(|m| !matches!(m.id, ModelId::Short(_))) {
            assert!(!supports(model.id, "brightness"), "{}", model.key);
        }
    }

    #[test]
    fn every_short_model_stays_read_only_outside_this_path() {
        for info in crate::model::MODELS {
            let ModelId::Short(m) = info.id else { continue };
            assert!(!info.writable);
            for id in ["brightness", "contrast"] {
                assert!(
                    m.catalog().iter().any(|s| s.id == id && s.risk == crate::catalog::Risk::Blocked),
                    "{} {id}",
                    info.key
                );
            }
        }
    }

    #[test]
    fn an_unclear_monitor_is_refused() {
        let hdr = |v| plan(&values(&[(83, v)]), "brightness", 60);
        assert_eq!(hdr(b"001"), Err(Refusal::NotAvailableInHdr { id: "brightness" }));
        assert_eq!(hdr(b"002"), Err(Refusal::HdrUnknown));
        assert_eq!(hdr(b"---"), Err(Refusal::HdrUnknown));
        assert_eq!(plan(&values(&[(50, b"---")]), "brightness", 60), Err(Refusal::StartingModeUnknown));
        assert_eq!(
            plan(&values(&[(50, b"001")]), "brightness", 60),
            Err(Refusal::ModeChanged { expected: "user", found: Some("fps") })
        );
        assert_eq!(plan(&values(&[(16, b"---")]), "brightness", 60), Err(Refusal::NotAvailable { id: "brightness" }));
        assert_eq!(plan(&[0; 11], "brightness", 60), Err(Refusal::NotAvailable { id: "brightness" }));
        assert!(matches!(plan(&[], "brightness", 60), Err(Refusal::Codec { .. })));
    }

    #[test]
    fn the_read_back_names_what_differs() {
        let before = values(&[]);
        let write = plan(&before, "brightness", 60).unwrap();
        let after = |edit| write.unexpected(&before, &values(edit));
        assert!(after(&[(16, b"060")]).is_empty());
        assert_eq!(after(&[]), ["Brightness"]);
        assert_eq!(after(&[(16, b"---")]), ["Brightness"]);
        assert_eq!(after(&[(16, b"060"), (17, b"050"), (50, b"001")]), ["CurMode", "Contrast"]);
        assert_eq!(after(&[(16, b"060"), (83, b"001")]), ["HDR"]);
    }
}
