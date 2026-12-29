//! Translate extensible IPC identifiers to the closed set of operations understood by this build.
use crate::{
    local::{DaemonDeviceInfo, DaemonError, Request as Job, Response as Reply},
    service::ServiceSender,
};
use moncontrol_ipc::*;
use moncontrol_protocol::{MODELS, ModelId, PlanPreview, Refusal, plan::Reviewed, profiles::import_gi_export};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn model(id: ModelId) -> Model {
    let info = id.info();
    Model { key: info.key.into(), name: info.name.into(), writable: info.writable }
}
fn device(d: DaemonDeviceInfo) -> Device {
    Device { path: d.path, serial: d.serial, product: d.product, model: d.identified.then(|| model(d.model)) }
}

fn mode_key(id: ModelId, mode: &str) -> Result<&'static str, RemoteError> {
    id.resolve_mode_key(mode).ok_or_else(|| {
        RemoteError::usage(
            "unknown_mode",
            format!(
                "unknown picture mode {mode:?}; known: {}",
                id.picture_modes()
                    .iter()
                    .map(|key| match id.mode_aliases().iter().find(|(_, k)| k == key) {
                        Some((alias, _)) => format!("{key} (alias: {alias})"),
                        None => key.to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )
    })
}

fn reviewed(w: Option<WireReviewed>) -> Result<Option<Reviewed>, RemoteError> {
    w.map(|w| {
        let fingerprint = w.fingerprint.parse().map_err(|_| RemoteError::usage("usage", "invalid plan fingerprint"))?;
        let from_mode = w
            .from_mode
            .map(|key| {
                MODELS
                    .iter()
                    .find_map(|m| m.id.resolve_mode_key(&key))
                    .ok_or_else(|| RemoteError::usage("usage", "--from-mode expects a known picture mode key"))
            })
            .transpose()?;
        Ok(Reviewed { fingerprint, from_mode })
    })
    .transpose()
}

fn labels(id: ModelId, change: &Value) -> Value {
    let mut labels = json!({});
    for item in std::iter::once(&change["change"]).chain(change["effects"].as_array().into_iter().flatten()) {
        if let Some(key) = item["id"].as_str()
            && let Some(s) = id.catalog().iter().find(|s| s.id == key)
        {
            labels[key] = json!(s);
        }
    }
    labels
}

fn outcome(plan: PlanPreview, result: PlanExecResult, mismatched: Vec<usize>) -> Outcome {
    let data = json!(plan);
    Outcome {
        model: plan.model.info().key.into(),
        labels: labels(plan.model, &data),
        plan: data,
        result,
        mismatched,
        fingerprint: plan.fingerprint.map(|f| f.to_string()),
        from_mode: plan.from_mode.map(str::to_owned),
        steps: plan.steps.iter().map(|s| Step { wait_ms: s.wait_ms, verify: s.verify }).collect(),
    }
}

impl From<DaemonError> for RemoteError {
    fn from(error: DaemonError) -> Self {
        let message = error.to_string();
        let kind = match error {
            DaemonError::UnknownSetting { .. } => return Self::usage("unknown_setting", message),
            DaemonError::MultipleDevices { devices } => {
                return Self {
                    data: json!(devices.into_iter().map(device).collect::<Vec<_>>()),
                    ..Self::usage("multiple_devices", message)
                };
            }
            DaemonError::Refused(Refusal::UnknownSetting { id }) => {
                return Self::usage("unknown_setting", format!("unknown setting {id:?}"));
            }
            DaemonError::Refused(Refusal::NoSavedProfile { model, mode, saved_modes }) => {
                if let Err(error) = mode_key(model, &mode) {
                    return error;
                }
                return Self { data: json!({"saved_modes": saved_modes}), ..Self::usage("no_saved_profile", message) };
            }
            DaemonError::Refused(Refusal::WrongModel { expected, got }) => {
                return Self::usage(
                    "wrong_model",
                    format!("profile is for {}, expected {}", got.info().key, expected.info().key),
                );
            }
            DaemonError::Refused(r) => {
                let mut data = json!(r);
                // The sole writable model supplies names for interlocks in this version.
                data["labels"] = labels(MODELS[0].id, &data);
                return Self { class: ErrorClass::Refused, kind: "refusal".into(), message: r.to_string(), data };
            }
            DaemonError::PostWriteRead { plan, message, .. } => {
                return Self {
                    kind: "verification_read_failed".into(),
                    class: ErrorClass::Unverified,
                    message,
                    data: json!(outcome(*plan, PlanExecResult::Unknown, vec![])),
                };
            }
            DaemonError::VersionMismatch { daemon, client } => return Self::mismatch(daemon, client),
            DaemonError::Busy { .. } => "busy",
            DaemonError::Timeout { .. } => "timeout",
            DaemonError::BadResponse { .. } => "bad_response",
            DaemonError::NotFound { .. } => "not_found",
            DaemonError::Unsupported { .. } => "unsupported",
            DaemonError::ModelMismatch { .. } => "model_mismatch",
            DaemonError::Hid { .. } => "hid_error",
            DaemonError::Codec { .. } => "codec_error",
            DaemonError::StaleReminder { .. } => "stale_reminder",
            DaemonError::InvalidReply { .. } => "invalid_reminder_reply",
            DaemonError::InvalidRequest { .. } => "daemon_error",
        };
        Self::runtime(kind, message)
    }
}

pub(crate) fn dispatch(
    req: Request,
    sender: &ServiceSender,
    limit: Duration,
    mut budget: impl FnMut(Duration),
) -> Result<Response, RemoteError> {
    let mut run = |job| {
        sender.send_request_with_deadline(job, Some(Instant::now() + limit), &mut budget).map_err(RemoteError::from)
    };
    let job = match req {
        Request::Ping {} | Request::Activate {} => unreachable!("handled before worker dispatch"),
        Request::Action { .. } => return Err(RemoteError::unsupported()),
        Request::Settings { model: key } => {
            let info = match key {
                None => &MODELS[0],
                Some(k) => moncontrol_protocol::model::by_key(&k).ok_or_else(|| {
                    RemoteError::usage(
                        "unknown_model",
                        format!(
                            "unknown model {k:?}; known: {}",
                            MODELS.iter().map(|m| m.key).collect::<Vec<_>>().join(", ")
                        ),
                    )
                })?,
            };
            return Ok(Response::Settings {
                model: model(info.id),
                settings: info.id.catalog().iter().map(|s| json!(s)).collect(),
            });
        }
        Request::ListDevices {} => Job::ListDevices,
        Request::ReadDevice { path } => Job::ReadDevice { path },
        Request::ReadReports { path } => Job::ReadReports { path },
        Request::Probe { path, ids, pause } => Job::Probe { path, ids, pause },
        Request::ProbeReport { path, pause } => {
            let Reply::ProbeCandidates { candidates } = run(Job::ProbeCandidates)? else { unreachable!() };
            let chosen = crate::probe::select_candidate(
                candidates.into_iter().map(crate::decode_candidate).collect(),
                path.as_deref(),
            )?;
            let mut report = crate::ProbeReport::new(&chosen, pause);
            while let Some(ids) = report.next_batch() {
                let Reply::Probed { batch } = run(Job::Probe { path: chosen.path.clone(), ids: ids.to_vec(), pause })?
                else {
                    unreachable!()
                };
                report.add(crate::decode_batch(batch));
            }
            return Ok(crate::probe::response(&report));
        }
        Request::PlanSet { path, expected_serial, id, value, confirm, reviewed: w, apply } => {
            Job::PlanSet { path, expected_serial, id, value, confirm, reviewed: reviewed(w)?, apply }
        }
        Request::PlanSavedMode { path, expected_serial, mode, confirm, reviewed: w, apply } => Job::PlanSwitchMode {
            path,
            expected_serial,
            profile: crate::local::ModeSource::Saved(mode),
            confirm,
            reviewed: reviewed(w)?,
            apply,
        },
        Request::PlanSwitchMode { path, expected_serial, mode, gi, confirm, reviewed: w, apply } => {
            let reviewed = reviewed(w)?;
            let imported = import_gi_export(gi.trim_start_matches('\u{feff}'))
                .map_err(|e| RemoteError::runtime("invalid_gi_export", e.to_string()))?;
            let id = imported
                .first()
                .ok_or_else(|| RemoteError::runtime("invalid_gi_export", "empty export"))?
                .profile
                .model;
            let key = mode_key(id, &mode)?;
            let profile = imported
                .into_iter()
                .find(|i| i.profile.mode == key)
                .ok_or_else(|| RemoteError::usage("missing_mode", format!("export has no profile for mode {key}")))?
                .profile;
            Job::PlanSwitchMode {
                path,
                expected_serial,
                profile: crate::local::ModeSource::Provided(profile),
                confirm,
                reviewed,
                apply,
            }
        }
    };
    Ok(match run(job)? {
        Reply::Devices { devices } => Response::Devices { devices: devices.into_iter().map(device).collect() },
        Reply::Reports { model, values, status } => {
            Response::Reports { model: model.info().key.into(), values, status }
        }
        Reply::DeviceRead { read } => {
            let id = read.model;
            let snapshot = id
                .snapshot(&read.values, &read.status)
                .map_err(|e| RemoteError::runtime("codec_error", e.to_string()))?;
            let short = matches!(id, ModelId::Short(_));
            let mode_label = snapshot
                .settings
                .iter()
                .find(|s| s.id == "mode")
                .and_then(|s| match s.domain {
                    moncontrol_protocol::catalog::Domain::Enum { options } => {
                        options.iter().find(|(value, _)| *value == s.value).map(|(_, label)| *label)
                    }
                    _ => None,
                })
                .unwrap_or(snapshot.mode);
            let settings = snapshot
                .settings
                .iter()
                .map(|s| {
                    let mut data = json!(s);
                    data["ui_offset"] = json!(s.ui_value - s.value);
                    data
                })
                .collect();
            Response::DeviceRead {
                read: Box::new(DeviceRead {
                    device: Device {
                        path: read.path,
                        product: read.product,
                        serial: read.serial,
                        model: Some(model(id)),
                    },
                    hdr: read.hdr,
                    mode: Mode { key: snapshot.mode.into(), label: mode_label.into() },
                    available_modes: snapshot.available_modes.into_iter().map(str::to_owned).collect(),
                    settings,
                    short,
                    uart_version: short.then(|| moncontrol_protocol::short_models::uart(&read.values)).flatten(),
                }),
            }
        }
        Reply::PlanOutcome { outcome: o } => {
            Response::PlanOutcome { outcome: Box::new(outcome(o.plan, o.result, o.mismatched)) }
        }
        Reply::Probed { batch } => Response::Probed {
            batch: json!({"model_index":batch.model_index,"uart_version":batch.uart_version,"replies":batch.replies,"elapsed_ms":batch.elapsed_ms}),
        },
        _ => unreachable!("request and response operations agree"),
    })
}
