//! Modes & import: every picture mode with its stored profile, switching, and importing a
//! Gaming Intelligence export (preview, choose, save; never written to the monitor without
//! asking).

use super::title;
use crate::i18n::{self, mode_label, t, tf, Key};
use crate::store::{store, Source};
use crate::ui::{self, BadgeVariant, IconName, Size, Variant};
use moncontrol_protocol::profiles::{import_gi_export, ImportError, ImportedProfile};
use nsh_base::{dialog, theme};
use nsh_core::file_dialog::{FileFilter, OpenDialog};
use nsh_core::prelude::*;

fn import_error_text(e: &ImportError) -> String {
    match e {
        ImportError::Json(_) => t(Key::ImportJson).into(),
        ImportError::NotAnArray => t(Key::ImportNotGi).into(),
        ImportError::Empty => t(Key::ImportEmpty).into(),
        ImportError::UnknownModel(_) => t(Key::ImportUnknownModel).into(),
        ImportError::MixedModels => t(Key::ImportMixed).into(),
        ImportError::UnknownType(_) | ImportError::ModeMismatch { .. } | ImportError::BadField(_) => t(Key::ImportBadProfile).into(),
    }
}

/// A preview of an export waiting for the user to choose modes.
#[derive(Clone)]
struct Pending {
    items: Vec<ImportedProfile>,
}

impl PartialEq for Pending {
    fn eq(&self, other: &Self) -> bool {
        self.items.len() == other.items.len() && self.items.iter().zip(&other.items).all(|(a, b)| a.profile == b.profile)
    }
}

fn summary(p: &ImportedProfile) -> String {
    let cmd = |path: &str| p.profile.data["cmds"][path][0].as_i64();
    let lang = i18n::current();
    let brightness = cmd("Image.Brightness").map_or("—".into(), |v| v.to_string());
    let gamma = cmd("Image.Gamma").map_or("—".into(), |v| i18n::option_label("gamma", v as i32, lang));
    let shift = cmd("MSIOLEDCare.PixelShift").map_or("—".into(), |v| i18n::option_label("pixel_shift", v as i32, lang));
    format!(
        "{} {brightness} · {} {gamma} · {} {shift}",
        i18n::setting_label("brightness", lang),
        i18n::setting_label("gamma", lang),
        i18n::setting_label("pixel_shift", lang)
    )
}

/// Parse an export; on success open the preview (or report).
fn import_text(text: &str, pending: Signal<Option<Pending>>) {
    match import_gi_export(text) {
        Ok(items) => {
            let s = store();
            if let (Some(first), Some(model)) = (items.first(), s.model()) {
                if first.profile.model != model {
                    ui::toast(ui::Tone::Danger, tf(Key::ImportOtherModel, &[("name", first.profile.model.info().name)]));
                }
            }
            pending.set(Some(Pending { items }));
        }
        Err(e) => ui::toast(ui::Tone::Danger, import_error_text(&e)),
    }
}

fn pick_file(pending: Signal<Option<Pending>>) {
    spawn(async move {
        let answer = pick_paths(OpenDialog::files().filter(FileFilter::new("Gaming Intelligence", ["txt", "json"]))).await;
        let Ok(Some(paths)) = answer else { return };
        let Some(path) = paths.into_iter().next() else { return };
        match blocking(move || std::fs::read_to_string(path)).await {
            Ok(Ok(text)) => import_text(&text, pending),
            Ok(Err(e)) => ui::toast(ui::Tone::Danger, e.to_string()),
            Err(e) => ui::toast(ui::Tone::Danger, e.to_string()),
        }
    });
}

fn preview(pending: Signal<Option<Pending>>) -> impl IntoElement {
    let chosen = signal(Vec::<bool>::new());
    when(move || pending.with(|p| p.is_some()), move || {
        let items = pending.get_untracked().map(|p| p.items).unwrap_or_default();
        chosen.set(vec![true; items.len()]);
        let rows: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let mode = item.profile.mode;
                let wave = motion().entering(ui::motion::wave(i, 30.0));
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(ui::tokens::S3))
                    .min_h(px(ui::tokens::ROW))
                    .bind_motion(&wave)
                    .child(ui::checkbox::check(
                        Prop::bind(move || chosen.with(|c| c.get(i).copied().unwrap_or(false))),
                        move || mode_label(mode, i18n::current()).into(),
                        move |on| chosen.update(|c| c[i] = on),
                    ))
                    .child(view().flex_1())
                    .child(text(summary(item)).text_xs().text_color(move || theme().muted_foreground))
                    .into_element()
            })
            .collect();
        let close = move || pending.set(None);
        dialog()
            .on_cancel(close)
            .label(Prop::bind(|| SharedString::from(t(Key::ImportPreviewTitle))))
            .child(
                view()
                    .w(px(520.0))
                    .p(px(ui::tokens::S6))
                    .gap(px(ui::tokens::S4))
                    .rounded(move || ui::tokens::radius_lg())
                    .bg(move || theme().popover)
                    .child(text(move || t(Key::ImportPreviewTitle)).text_base().font_weight(FontWeight::MEDIUM))
                    .child(view().children(rows))
                    .child(
                        view()
                            .flex_row()
                            .justify_end()
                            .gap(px(ui::tokens::S2))
                            .child(ui::btn(|| SharedString::from(t(Key::Cancel)), Variant::Ghost, Size::Md, close))
                            .child(ui::btn(|| SharedString::from(t(Key::Apply)), Variant::Primary, Size::Md, move || confirm(pending, chosen))),
                    ),
            )
    })
}

fn confirm(pending: Signal<Option<Pending>>, chosen: Signal<Vec<bool>>) {
    let s = store();
    let Some(p) = pending.get_untracked() else { return };
    let picked: Vec<ImportedProfile> = p.items.into_iter().zip(chosen.get_untracked()).filter(|(_, on)| *on).map(|(i, _)| i).collect();
    let current = s.mode();
    let model = s.model();
    let includes_current = picked.iter().any(|i| Some(i.profile.model) == model && Some(i.profile.mode) == current);
    let n = s.save_imported(picked);
    pending.set(None);
    ui::toast(ui::Tone::Success, tf(Key::ImportDone, &[("n", &n.to_string())]));
    if let (true, Some(mode)) = (includes_current, current) {
        spawn(async move {
            let answer = ui::ask(ui::Confirm {
                title: tf(Key::ApplyNowTitle, &[("mode", &mode_label(mode, i18n::current()))]),
                body: String::new(),
                confirm: ("apply", t(Key::Apply).into()),
                destructive: false,
                cancel: ("cancel", t(Key::Cancel).into()),
            })
            .await;
            if answer.as_deref() == Some("apply") {
                s.switch_mode(mode);
            }
        });
    }
}

pub fn page() -> impl IntoElement {
    let s = store();
    let pending = signal(None::<Pending>);
    view()
        .gap(px(ui::tokens::S4))
        .child(
            view()
                .flex_row()
                .items_center()
                .child(title(Key::ModesImport))
                .child(view().flex_1())
                .child(ui::btn_with(|| SharedString::from(t(Key::ImportGi)), Variant::Secondary, Size::Md, Some(IconName::Import), false, move || pick_file(pending))),
        )
        .child(ui::surface().p(px(ui::tokens::S2)).child(dynamic(move || {
            let model = s.model();
            untracked(|| {
                let Some(model) = model else {
                    return ui::empty(IconName::Monitor, || t(Key::NotFound).into(), None, None).into_element();
                };
                view()
                    .children(model.picture_modes().iter().map(move |&m| {
                        let source = move || s.profile(model, m).map(|p| p.source);
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(ui::tokens::S3))
                            .min_h(px(ui::tokens::ROW + 4.0))
                            .px(px(ui::tokens::S2))
                            .test_id(m)
                            .child(text(move || mode_label(m, i18n::current())).text_sm().w(px(140.0)))
                            .child(when(move || s.mode() == Some(m), || ui::badge(|| t(Key::CurrentMode).into(), BadgeVariant::Success)))
                            .child(view().flex_1())
                            .child(
                                text(move || match source() {
                                    Some(Source::Imported) => t(Key::Imported),
                                    Some(Source::FromMonitor) => t(Key::FromMonitor),
                                    None => t(Key::NoProfile),
                                })
                                .text_xs()
                                .text_color(move || theme().muted_foreground),
                            )
                            .child(ui::btn(
                                || SharedString::from(t(Key::Switch)),
                                Variant::Outline,
                                Size::Sm,
                                move || s.switch_mode(m),
                            ).disabled(Prop::bind(move || s.mode() == Some(m) || s.mode_block(m).is_some() || s.write_block().is_some())))
                    }))
                    .into_element()
            })
        })))
        .child(preview(pending))
}
