//! Stored per-mode profiles and Gaming Intelligence export import (model-independent).
//!
//! A [`ModeProfile`] is the full setting set of one picture mode of one model, kept as
//! model-specific JSON `data`. Only that model's code interprets `data`.

use crate::model::{self, ModelId};
use serde_json::{Value, json};
use std::collections::BTreeSet;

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
    DuplicateMode(&'static str),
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
            ImportError::ModeMismatch { app_type, cur_mode } => {
                write!(f, "profile type {app_type} does not match its CurMode {cur_mode}")
            }
            ImportError::BadField(p) => write!(f, "field {p} has an unexpected type"),
            ImportError::DuplicateMode(m) => write!(f, "the export contains duplicate profiles for mode {m}"),
        }
    }
}
impl std::error::Error for ImportError {}

/// Parse a Gaming Intelligence profile export. Detects the model from `ModelIndex` and
/// dispatches to that model's importer.
pub fn import_gi_export(json: &str) -> Result<Vec<ImportedProfile>, ImportError> {
    let json = json.trim_start_matches('\u{feff}');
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
        // Profiles only feed mode switches, which a read-only model refuses.
        ModelId::Mpg271qrQdOledX50
        | ModelId::Mpg341cqrQdOledX36
        | ModelId::Short(_)
        | ModelId::Mag401qr20
        | ModelId::Mag271kpd7
        | ModelId::Mag322urd16
        | ModelId::MegX
        | ModelId::Mpgoled322urdy24 => Err(ImportError::UnknownModel(idx)),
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
        let mode = info
            .id
            .picture_modes()
            .iter()
            .copied()
            .find(|m| *m == mode)
            .or_else(|| info.id.mode_aliases().iter().find(|(alias, _)| *alias == mode).map(|(_, key)| *key))
            .ok_or_else(|| ImportError::BadField("mode".into()))?;
        let data = v.get("data").filter(|d| d.is_object()).ok_or_else(|| ImportError::BadField("data".into()))?;
        Ok(ModeProfile { model: info.id, mode, data: data.clone() })
    }
}

pub const PROFILE_BACKUP_VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq)]
pub enum BackupError {
    Json(String),
    NotABackup,
    UnsupportedVersion(u64),
    Empty,
    DuplicateProfile { model: ModelId, mode: &'static str },
    MixedModels,
    WrongModel { expected: ModelId, got: ModelId },
    InvalidProfile { index: usize, error: ImportError },
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackupError::Json(e) => write!(f, "not valid JSON: {e}"),
            BackupError::NotABackup => write!(f, "not a MonControl profile backup"),
            BackupError::UnsupportedVersion(v) => write!(f, "unsupported backup version {v}"),
            BackupError::Empty => write!(f, "the backup contains no profiles"),
            BackupError::DuplicateProfile { mode, .. } => {
                write!(f, "the backup contains duplicate profiles for mode {mode}")
            }
            BackupError::MixedModels => write!(f, "the backup mixes profiles of several monitor models"),
            BackupError::WrongModel { expected, got } => {
                write!(f, "backup is for {}, not {}", got.info().name, expected.info().name)
            }
            BackupError::InvalidProfile { index, error } => {
                write!(f, "profile #{} is invalid: {error}", index + 1)
            }
        }
    }
}
impl std::error::Error for BackupError {}

fn mode_sort_key(p: &ModeProfile) -> (ModelId, usize, &'static str) {
    let rank = p.model.picture_modes().iter().position(|&m| m == p.mode).unwrap_or(usize::MAX);
    (p.model, rank, p.mode)
}

/// Serialize `profiles` as a versioned MonControl profile backup.
pub fn export_profile_backup(profiles: &[ModeProfile]) -> Result<String, BackupError> {
    if profiles.is_empty() {
        return Err(BackupError::Empty);
    }
    for (index, p) in profiles.iter().enumerate() {
        p.model.validate_profile(p).map_err(|error| BackupError::InvalidProfile { index, error })?;
    }
    let first_model = profiles[0].model;
    if profiles.iter().any(|p| p.model != first_model) {
        return Err(BackupError::MixedModels);
    }
    let mut seen = BTreeSet::new();
    for p in profiles {
        if !seen.insert((p.model, p.mode)) {
            return Err(BackupError::DuplicateProfile { model: p.model, mode: p.mode });
        }
    }
    let mut sorted: Vec<&ModeProfile> = profiles.iter().collect();
    sorted.sort_by_key(|p| mode_sort_key(p));
    let root = json!({
        "version": PROFILE_BACKUP_VERSION,
        "profiles": sorted.into_iter().map(ModeProfile::to_json).collect::<Vec<_>>(),
    });
    serde_json::to_string_pretty(&root).map_err(|e| BackupError::Json(e.to_string()))
}

/// Parse and atomically validate a versioned MonControl profile backup.
pub fn import_profile_backup(json: &str, expected_model: Option<ModelId>) -> Result<Vec<ModeProfile>, BackupError> {
    let json = json.trim_start_matches('\u{feff}');
    let root: Value = serde_json::from_str(json).map_err(|e| BackupError::Json(e.to_string()))?;
    let obj = root.as_object().ok_or(BackupError::NotABackup)?;
    let version = obj.get("version").and_then(Value::as_u64).ok_or(BackupError::NotABackup)?;
    let items = obj.get("profiles").and_then(Value::as_array).ok_or(BackupError::NotABackup)?;
    if version != PROFILE_BACKUP_VERSION {
        return Err(BackupError::UnsupportedVersion(version));
    }
    if items.is_empty() {
        return Err(BackupError::Empty);
    }
    let mut parsed = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let p = ModeProfile::from_json(item)
            .and_then(|p| p.model.validate_profile(&p).map(|()| p))
            .map_err(|error| BackupError::InvalidProfile { index, error })?;
        parsed.push(p);
    }
    let first_model = parsed[0].model;
    if parsed.iter().any(|p| p.model != first_model) {
        return Err(BackupError::MixedModels);
    }
    if let Some(expected) = expected_model
        && first_model != expected
    {
        return Err(BackupError::WrongModel { expected, got: first_model });
    }
    let mut seen = BTreeSet::new();
    for p in &parsed {
        if !seen.insert((p.model, p.mode)) {
            return Err(BackupError::DuplicateProfile { model: p.model, mode: p.mode });
        }
    }
    Ok(parsed)
}
