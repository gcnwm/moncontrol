//! What a whole probe found, for a public issue: the CLI's `probe` and the app's diagnostic
//! report. It never has the HID path, a serial number or the EDID.

use crate::{PROBE_BATCH, ProbeBatch, ProbeCandidate};
use moncontrol_protocol::model::{ModelInfo, by_gi_index};
use moncontrol_protocol::short::{READS, ShortRead, ShortValue, by_id};
use std::fmt::Write as _;
use std::time::Duration;

/// A probe of one monitor, filled batch by batch: ask for [`Self::next_batch`], read it, then
/// [`Self::add`] it, until there is none left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReport {
    pub vendor_id: u16,
    pub product_id: u16,
    pub interface: i32,
    pub product: Option<String>,
    pub pause: bool,
    /// Everything read so far.
    pub all: ProbeBatch,
    /// The monitor stopped answering, so the rest wasn't read.
    pub stopped: bool,
}

/// One command's decoded answer.
pub struct ProbeRow<'a> {
    pub read: &'static ShortRead,
    pub answer: ProbeAnswer,
    pub raw: &'a [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeAnswer {
    NoReply,
    Malformed,
    Value(ShortValue),
}

impl ProbeReport {
    pub fn new(c: &ProbeCandidate, pause: bool) -> Self {
        Self {
            vendor_id: c.vendor_id,
            product_id: c.product_id,
            interface: c.interface,
            product: c.product.clone(),
            pause,
            all: ProbeBatch {
                model_index: None,
                uart_version: None,
                replies: Vec::new(),
                elapsed: Duration::ZERO,
            },
            stopped: false,
        }
    }

    /// How many commands a full probe reads.
    pub fn total() -> usize {
        READS.len()
    }

    pub fn done(&self) -> usize {
        self.all.replies.len()
    }

    /// The commands to read next, `None` once the probe is over.
    pub fn next_batch(&self) -> Option<Vec<u16>> {
        let rest = READS.get(self.done()..).filter(|r| !r.is_empty() && !self.stopped)?;
        Some(rest.iter().take(PROBE_BATCH).map(|r| r.id).collect())
    }

    /// Take in the answers to [`Self::next_batch`]. A monitor may stay silent about commands it
    /// doesn't know, so only one that no longer answers even the model and UART version queries
    /// is given up on.
    pub fn add(&mut self, batch: ProbeBatch) {
        self.stopped = batch.replies.is_empty()
            || batch.model_index.is_none()
                && batch.uart_version.is_none()
                && batch.replies.iter().all(|r| r.raw.is_empty());
        self.all.model_index = self.all.model_index.or(batch.model_index);
        self.all.uart_version = self.all.uart_version.or(batch.uart_version);
        self.all.elapsed += batch.elapsed;
        self.all.replies.extend(batch.replies);
    }

    /// The supported model, as `Monitor::open` decides it: a known model on another USB ID isn't
    /// supported yet.
    pub fn model(&self) -> Option<&'static ModelInfo> {
        by_gi_index(i64::from(self.all.model_index?))
            .filter(|m| m.matches_usb(self.vendor_id, self.product_id, self.interface))
    }

    pub fn rows(&self) -> impl Iterator<Item = ProbeRow<'_>> {
        self.all.replies.iter().filter_map(|reply| {
            let read = by_id(reply.id)?;
            let answer = if reply.raw.is_empty() {
                ProbeAnswer::NoReply
            } else {
                read.decode(&reply.raw).map_or(ProbeAnswer::Malformed, ProbeAnswer::Value)
            };
            Some(ProbeRow { read, answer, raw: &reply.raw })
        })
    }

    /// The report as people read it.
    pub fn to_text(&self) -> String {
        let shown = |v: Option<u8>| v.map_or("unknown".to_owned(), |v| v.to_string());
        let mut out = String::new();
        let _ = writeln!(
            out,
            "USB:          {:04X}:{:04X} interface {}",
            self.vendor_id, self.product_id, self.interface
        );
        let _ = writeln!(out, "Product:      {}", self.product.as_deref().unwrap_or("unknown"));
        let _ = writeln!(out, "Model index:  {}", shown(self.all.model_index));
        let _ = writeln!(out, "Supported:    {}", self.model().map_or("no", |m| m.name));
        let _ = writeln!(out, "UART version: {}", shown(self.all.uart_version));
        let _ = writeln!(
            out,
            "Read:         {} commands in {} ms ({} pause)",
            self.rows().count(),
            self.all.elapsed.as_millis(),
            if self.pause { "100 ms" } else { "no" }
        );
        out.push('\n');
        for ProbeRow { read, answer, raw } in self.rows() {
            let value = match answer {
                ProbeAnswer::NoReply => "no_reply".to_owned(),
                ProbeAnswer::Malformed => "malformed".to_owned(),
                ProbeAnswer::Value(ShortValue::Number(n)) => n.to_string(),
                ProbeAnswer::Value(ShortValue::Bytes([a, b, c])) => format!("[{a},{b},{c}]"),
                ProbeAnswer::Value(ShortValue::Mode(m)) => format!("\"{}\"", m.escape_ascii()),
            };
            let _ = writeln!(
                out,
                "{:>3} {:<34} {value:<14} {}",
                read.id,
                read.name,
                raw.escape_ascii()
            );
        }
        if self.stopped {
            out.push_str("\nStopped early: the monitor stopped answering.\n");
        }
        out
    }
}
