//! Stored per-mode profiles and Gaming Intelligence export import (model-independent).
//!
//! A [`ModeProfile`] is the full setting set of one picture mode of one model, kept as
//! model-specific JSON `data`. Only that model's code interprets `data`.

use crate::model::{self, ModelId};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq)]
pub struct ModeProfile {
    pub model: ModelId,
    /// Picture-mode key from [`ModelId::picture_modes`].
    pub mode: &'static str,
    pub data: Value,
}

#[derive(Debug, Clone)]
pub struct ImportedProfile {
    pub profile: ModeProfile,
    /// `FileName` of the export entry (empty if absent).
    pub file_name: String,
    /// Field paths the export did not contain; those keep the app defaults.
    pub missing_paths: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ImportError {
    Json(String),
    NotAnArray,
    Empty,
    UnknownModel(i64),
    MixedModels,
    UnknownType(i64),
    ModeMismatch { app_type: i64, cur_mode: i64 },
    BadField(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::Json(e) => write!(f, "not valid JSON: {e}"),
            ImportError::NotAnArray => write!(f, "not a Gaming Intelligence profile export (expected a JSON array)"),
            ImportError::Empty => write!(f, "the export contains no profiles"),
            ImportError::UnknownModel(i) => write!(f, "unsupported monitor model (ModelIndex {i})"),
            ImportError::MixedModels => write!(f, "the export mixes profiles of several monitor models"),
            ImportError::UnknownType(t) => write!(f, "unknown picture mode type {t}"),
            ImportError::ModeMismatch { app_type, cur_mode } => write!(f, "profile type {app_type} does not match its CurMode {cur_mode}"),
            ImportError::BadField(p) => write!(f, "field {p} has an unexpected type"),
        }
    }
}
impl std::error::Error for ImportError {}

/// Parse a Gaming Intelligence profile export. Detects the model from `ModelIndex` and
/// dispatches to that model's importer.
pub fn import_gi_export(json: &str) -> Result<Vec<ImportedProfile>, ImportError> {
    let root: Value = serde_json::from_str(json).map_err(|e| ImportError::Json(e.to_string()))?;
    let items = root.as_array().ok_or(ImportError::NotAnArray)?;
    let first = items.first().ok_or(ImportError::Empty)?;
    let index = |v: &Value| v.get("ModelIndex").and_then(Value::as_i64);
    let idx = index(first).ok_or_else(|| ImportError::BadField("ModelIndex".into()))?;
    if items.iter().any(|v| index(v) != Some(idx)) {
        return Err(ImportError::MixedModels);
    }
    let info = model::by_gi_index(idx).ok_or(ImportError::UnknownModel(idx))?;
    match info.id {
        ModelId::Mpg322urQdOledX24 => crate::models::mpg322ur_x24::profiles::import(items),
    }
}

impl ModeProfile {
    /// `{"model": key, "mode": key, "data": data}`.
    pub fn to_json(&self) -> Value {
        json!({ "model": self.model.info().key, "mode": self.mode, "data": self.data })
    }

    pub fn from_json(v: &Value) -> Result<ModeProfile, ImportError> {
        let key = v.get("model").and_then(Value::as_str).ok_or_else(|| ImportError::BadField("model".into()))?;
        let info = model::by_key(key).ok_or_else(|| ImportError::BadField("model".into()))?;
        let mode = v.get("mode").and_then(Value::as_str).ok_or_else(|| ImportError::BadField("mode".into()))?;
        let mode = info.id.picture_modes().iter().copied().find(|m| *m == mode).ok_or_else(|| ImportError::BadField("mode".into()))?;
        let data = v.get("data").filter(|d| d.is_object()).ok_or_else(|| ImportError::BadField("data".into()))?;
        Ok(ModeProfile { model: info.id, mode, data: data.clone() })
    }
}
