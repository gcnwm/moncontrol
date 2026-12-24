//! Preferences' diagnostic report: its row, and the dialog that shows the whole text before it is
//! copied or saved. Nothing leaves the app by itself; "Open GitHub issue" opens the forms only.

use super::modes::write_atomic;
use crate::app_menu::NEW_ISSUE;
use crate::diagnostics;
use crate::i18n::{Key, t, tf};
use crate::ui::{self, Size, Tone, Variant};
use nsh_base::theme;
use nsh_core::element::ClipboardWrite;
use nsh_core::file_dialog::FileFilter;
use nsh_core::prelude::*;

pub fn section() -> impl IntoElement {
    let open = signal(false);
    let trigger = element_ref();
    view()
        .child(ui::form_group(
            Some(ui::txt(|| t(Key::Diagnostics).into())),
            [ui::row(
                0,
                None,
                || t(Key::DiagnosticReport).into(),
                Some(Box::new(|| t(Key::DiagnosticReportHint).into())),
                ui::btn_with(
                    || SharedString::from(t(Key::DiagnosticCreate)),
                    Variant::Secondary,
                    Size::Sm,
                    None,
                    false,
                    move || open.set(true),
                )
                .test_id("diagnostic-report")
                .element_ref(&trigger),
            )
            .into_element()],
            None,
        ))
        .child(when(move || open.get(), move || report_dialog(open, trigger)))
}

/// What the last command did, under the text.
type Note = Option<(Tone, SharedString)>;

/// The report is made while the dialog is open; closing it stops the probe.
fn report_dialog(open: Signal<bool>, trigger: ElementRef) -> impl IntoElement {
    let report = signal(None::<String>);
    let progress = signal((0_usize, 0_usize));
    let note = signal(None as Note);
    spawn(async move {
        let text = diagnostics::collect(move |done, total| progress.set((done, total))).await;
        report.set(Some(text));
    });

    let close = move || {
        open.set(false);
        trigger.focus();
    };
    let say = move |tone, text: String| note.set(Some((tone, text.into())));
    let copy = move || {
        let Some(text) = report.get_untracked() else { return };
        spawn(async move {
            match set_clipboard_text(text).await {
                ClipboardWrite::Written | ClipboardWrite::Requested => {
                    say(Tone::Success, t(Key::DiagnosticCopied).into())
                }
                ClipboardWrite::Failed => say(Tone::Danger, t(Key::DiagnosticCopyFailed).into()),
            }
        });
    };
    let save = move || {
        let Some(text) = report.get_untracked() else { return };
        spawn(async move {
            let failed = |e: String| say(Tone::Danger, tf(Key::DiagnosticSaveFailed, &[("error", &e)]));
            let dialog = file_dialog().file_name("moncontrol-report.txt").filter(FileFilter::new("Text", ["txt"]));
            let path = match dialog.save_file().await {
                Ok(Some(path)) => path,
                Ok(None) => return,
                Err(e) => return failed(e.to_string()),
            };
            match blocking(move || write_atomic(&path, text.as_bytes())).await {
                Ok(Ok(())) => say(Tone::Success, t(Key::DiagnosticSaved).into()),
                Ok(Err(e)) => failed(e.to_string()),
                Err(e) => failed(e.to_string()),
            }
        });
    };
    let open_issue = move || {
        spawn(async move {
            if !open_url(NEW_ISSUE).await {
                say(Tone::Danger, tf(Key::DiagnosticOpenFailed, &[("url", NEW_ISSUE)]));
            }
        });
    };

    let making = move || report.with(Option::is_none);
    let status = move || {
        let (done, total) = progress.get();
        SharedString::from(if total == 0 {
            t(Key::DiagnosticPreparing).to_owned()
        } else {
            tf(Key::DiagnosticReading, &[("done", &done.to_string()), ("total", &total.to_string())])
        })
    };
    let muted = move || theme().muted_foreground;
    let body = view()
        .flex_shrink(1.0)
        .min_h(px(0.0))
        .gap(px(ui::tokens::S2))
        .child(text(|| t(Key::DiagnosticPrivacy)).text_size(ui::tokens::body_size()).text_color(muted))
        .child(view().h(px(ui::tokens::TEXT_BOX_H)).flex_shrink(1.0).child(dynamic(move || {
            if making() {
                view()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(ui::tokens::S2))
                    .child(ui::spinner().label(status))
                    .child(text(status).text_size(ui::tokens::body_size()).text_color(muted).tabular_nums())
                    .into_element()
            } else {
                let fade = motion().entering(ui::motion::fade_in(ui::motion::FAST));
                view()
                    .flex_1()
                    .bind_motion(&fade)
                    .child(
                        ui::text_box(move || report.get().unwrap_or_default(), || t(Key::DiagnosticReport).into())
                            .test_id("diagnostic-text"),
                    )
                    .into_element()
            }
        })))
        // Always one line high, so nothing moves when it speaks.
        .child(
            text(move || note.get().map(|(_, text)| text).unwrap_or_default())
                .min_h(px(ui::tokens::H_XS))
                .text_size(ui::tokens::body_size())
                .text_color(move || {
                    if matches!(note.get(), Some((Tone::Danger, _))) {
                        ui::tokens::danger()
                    } else {
                        theme().muted_foreground
                    }
                })
                .role(AccessibilityRole::Status),
        );
    let command = move |label: Key, variant, run: Box<dyn Fn()>| {
        ui::btn_with(move || SharedString::from(t(label)), variant, Size::Md, None, Prop::bind(making), run)
    };
    ui::dialog::form_dialog(
        "diagnostic-report".into(),
        || t(Key::DiagnosticReport).into(),
        ui::tokens::DIALOG_WIDE_W,
        body,
        view()
            .flex_row()
            .gap(px(ui::tokens::S2))
            .child(ui::btn(|| SharedString::from(t(Key::MenuClose)), Variant::Secondary, Size::Md, close))
            .child(ui::btn(
                || SharedString::from(t(Key::DiagnosticOpenIssue)),
                Variant::Secondary,
                Size::Md,
                open_issue,
            ))
            .child(command(Key::DiagnosticSave, Variant::Secondary, Box::new(save)))
            .child(command(Key::DiagnosticCopy, Variant::Primary, Box::new(copy))),
        close,
    )
}
