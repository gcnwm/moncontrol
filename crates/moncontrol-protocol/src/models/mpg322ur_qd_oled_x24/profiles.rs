//! Gaming Intelligence profile export import and stored-profile (de)serialisation for the
//! MPG 322UR QD-OLED X24.
//!
//! Export entries are `ProfileInfo` objects: BaseCmd fields are `{"CmdValue", "Enabled",
//! "Visible", ...}` objects at `Group.Field` (or at the root for `CurMode`); plain fields
//! are integers or booleans. Keys are case-sensitive (the root has both `freesyncStatus`
//! and `FreeSyncStatus`).

use super::mode::Mode;
use super::profile::Profile;
use crate::model::ModelId;
use crate::profiles::{ImportError, ImportedProfile, ModeProfile};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

fn lookup<'a>(obj: &'a Value, path: &str) -> Option<&'a Value> {
    match path.split_once('.') {
        Some((group, field)) => obj.get(group)?.get(field),
        None => obj.get(path),
    }
}

fn int(v: &Value, path: &str) -> Result<i32, ImportError> {
    v.as_i64().and_then(|x| i32::try_from(x).ok()).ok_or_else(|| ImportError::BadField(path.to_string()))
}

fn boolean(v: &Value, path: &str) -> Result<bool, ImportError> {
    v.as_bool().ok_or_else(|| ImportError::BadField(path.to_string()))
}

fn import_one(item: &Value) -> Result<ImportedProfile, ImportError> {
    let app_type = item.get("Type").and_then(Value::as_i64).ok_or_else(|| ImportError::BadField("Type".into()))?;
    let mode = i32::try_from(app_type).ok().and_then(Mode::from_app_value).ok_or(ImportError::UnknownType(app_type))?;
    let cur_mode = lookup(item, "CurMode")
        .and_then(|c| c.get("CmdValue"))
        .and_then(Value::as_i64)
        .ok_or_else(|| ImportError::BadField("CurMode".into()))?;
    if cur_mode != i64::from(mode.index()) {
        return Err(ImportError::ModeMismatch { app_type, cur_mode });
    }

    let mut p = Profile::new(mode);
    let mut missing = Vec::new();
    let cmd_paths: Vec<&'static str> = p.cmd_fields().map(|(path, _)| path).collect();
    for path in cmd_paths {
        let Some(obj) = lookup(item, path) else {
            missing.push(path);
            continue;
        };
        let c = Profile::find_cmd(path).expect("path from cmd_fields");
        let field = |k: &str| obj.get(k).ok_or_else(|| ImportError::BadField(format!("{path}.{k}")));
        p.set_value(c, int(field("CmdValue")?, path)?);
        p.set_enabled(c, boolean(field("Enabled")?, path)?);
        p.set_visible(c, boolean(field("Visible")?, path)?);
    }
    let num_paths: Vec<(&'static str, bool)> = p.num_fields().map(|(path, is_bool, _)| (path, is_bool)).collect();
    for (path, is_bool) in num_paths {
        let Some(v) = lookup(item, path) else {
            missing.push(path);
            continue;
        };
        let n = Profile::find_num(path).expect("path from num_fields");
        p.set_num(n, if is_bool { boolean(v, path)? as i32 } else { int(v, path)? });
    }

    Ok(ImportedProfile {
        profile: ModeProfile { model: ModelId::Mpg322urQdOledX24, mode: mode.key(), data: to_data(&p) },
        file_name: item.get("FileName").and_then(Value::as_str).unwrap_or_default().to_string(),
        missing_paths: missing,
    })
}

/// Import every entry of an MPG 322UR QD-OLED X24 export (the caller has checked `ModelIndex`).
pub fn import(items: &[Value]) -> Result<Vec<ImportedProfile>, ImportError> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let imported = import_one(item)?;
        if !seen.insert(imported.profile.mode) {
            return Err(ImportError::DuplicateMode(imported.profile.mode));
        }
        out.push(imported);
    }
    Ok(out)
}

/// `{"cmds": {path: [value, enabled, visible]}, "nums": {path: value}}`.
pub fn to_data(p: &Profile) -> Value {
    let cmds: Map<String, Value> =
        p.cmd_fields().map(|(path, s)| (path.to_string(), json!([s.value, s.enabled, s.visible]))).collect();
    let nums: Map<String, Value> = p.num_fields().map(|(path, _, v)| (path.to_string(), json!(v))).collect();
    json!({ "cmds": cmds, "nums": nums })
}

/// Where catalogued setting `id` keeps its value in [`to_data`]'s JSON, as a JSON pointer:
/// `/cmds/<path>/0` (a command's value; its `enabled` / `visible` flags follow it) or
/// `/nums/<path>`. `None` for an id outside the catalog.
pub fn value_pointer(id: &str) -> Option<String> {
    use super::settings::{SETTINGS, TARGETS, Target};
    let i = SETTINGS.iter().position(|s| s.id == id)?;
    let escape = |p: &str| p.replace('~', "~0").replace('/', "~1");
    Some(match TARGETS[i] {
        Target::Cmd(c) => format!("/cmds/{}/0", escape(Profile::path(c))),
        Target::Num(n) => format!("/nums/{}", escape(super::fields::NUM_FIELDS[n.0 as usize].path)),
    })
}

/// Like [`value_pointer`], for the whole field: `/cmds/<path>` (value with its `enabled` and
/// `visible` flags; `enabled = false` in a captured profile means the value was not observed)
/// or `/nums/<path>`.
pub fn field_pointer(id: &str) -> Option<String> {
    let ptr = value_pointer(id)?;
    Some(ptr.strip_suffix("/0").map(str::to_owned).unwrap_or(ptr))
}

/// Inverse of [`to_data`]. Unknown paths are ignored; absent paths keep the app defaults.
pub fn from_data(mode: Mode, v: &Value) -> Result<Profile, ImportError> {
    let obj = v.as_object().ok_or_else(|| ImportError::BadField("data".into()))?;
    let cmds_val = obj.get("cmds");
    let nums_val = obj.get("nums");
    if cmds_val.is_none() && nums_val.is_none() {
        return Err(ImportError::BadField("data".into()));
    }
    let mut p = Profile::new(mode);
    if let Some(cmds_val) = cmds_val {
        let cmds = cmds_val.as_object().ok_or_else(|| ImportError::BadField("cmds".into()))?;
        for (path, s) in cmds {
            let Some(c) = Profile::find_cmd(path) else { continue };
            let bad = || ImportError::BadField(path.clone());
            let s = s.as_array().filter(|a| a.len() == 3).ok_or_else(bad)?;
            p.set_value(c, int(&s[0], path)?);
            p.set_enabled(c, boolean(&s[1], path)?);
            p.set_visible(c, boolean(&s[2], path)?);
        }
    }
    if let Some(nums_val) = nums_val {
        let nums = nums_val.as_object().ok_or_else(|| ImportError::BadField("nums".into()))?;
        for (path, x) in nums {
            let Some(n) = Profile::find_num(path) else { continue };
            p.set_num(n, int(x, path)?);
        }
    }
    Ok(p)
}
