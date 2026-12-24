//! `AlertDialog`: the platform's native confirm / multi-choice alert (focus, keyboard and
//! dismissal are the system's). Returns the chosen action id, `None` when dismissed.

use super::motion::{self as m, D2, SLOW};
use super::tokens::{self, S2, S4, S6};
use nsh_base::{AlertDialogAnswer, alert_dialog, dialog, theme};
use nsh_core::element::DialogCloser;
use nsh_core::prelude::*;

pub struct Confirm {
    pub title: String,
    pub body: String,
    /// (id, label)
    pub confirm: (&'static str, String),
    pub destructive: bool,
    pub cancel: (&'static str, String),
}

/// Ask; resolves to the id of the button pressed.
pub async fn ask(c: Confirm) -> Option<SharedString> {
    let mut d = alert_dialog().title(c.title).description(c.body).cancel(c.cancel.0, c.cancel.1);
    d = if c.destructive { d.destructive(c.confirm.0, c.confirm.1) } else { d.action(c.confirm.0, c.confirm.1) };
    d.show().await.ok().and_then(|r| r.action)
}

pub struct ChoiceDialog {
    pub title: String,
    pub body: String,
    /// Non-cancel actions in display order: `(id, label)`.
    pub actions: Vec<(&'static str, String)>,
    /// Native cancel-role action (bound to Escape on macOS/Windows/Linux): `(id, label)`.
    ///
    /// Callers MUST bind this to a local non-transmitting dismiss action when an explicit
    /// Cancel choice would send a physical command to hardware.
    pub cancel: (&'static str, String),
}

/// Show a multi-choice native alert dialog and return both the awaitable answer and its
/// [`DialogCloser`] so stale dialogs can be closed automatically if the monitor disconnects or
/// reminders are disabled.
///
/// NSH 0.11.0 binds Escape directly to the button with the native cancel role (`c.cancel`).
/// Putting all explicit hardware choices in `c.actions` and using `c.cancel` for local dismissal
/// ensures Escape never transmits a physical command.
pub fn show_choices(c: ChoiceDialog) -> (AlertDialogAnswer, Option<DialogCloser>) {
    let mut d = alert_dialog().title(c.title).description(c.body).close_on_escape(true);
    for (id, label) in c.actions {
        d = d.action(id, label);
    }
    d = d.cancel(c.cancel.0, c.cancel.1);
    let answer = d.show();
    let closer = answer.closer();
    (answer, closer)
}

/// A modal form or choice dialog in the window (a short decision with more than an alert holds):
/// its title, body and actions on the popup surface; it rises 10pt from 0.97 while it fades in
/// (`SLOW`); Escape and the backdrop call `on_cancel`. Present it by putting it in the view.
pub fn form_dialog(
    key: String,
    title: impl Fn() -> SharedString + Copy + 'static,
    width: f32,
    body: impl IntoElement,
    actions: impl IntoElement,
    on_cancel: impl Fn() + 'static,
) -> impl IntoElement {
    let enter = motion().entering(
        MotionSpec::new(KeyframeTiming::new(m::ms(SLOW)).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0.0, 1.0])
            .values(MotionChannel::TranslateY, [if m::reduced() { 0.0 } else { D2 + 2.0 }, 0.0])
            .values(MotionChannel::Scale, [if m::reduced() { 1.0 } else { 0.97 }, 1.0]),
    );
    let scrim = motion().entering(
        MotionSpec::new(KeyframeTiming::new(m::ms(SLOW)).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0.0, 1.0]),
    );
    // The dialog has no layout of its own: a scrim over the whole window, the panel centred on it.
    dialog().key(key).on_cancel(on_cancel).label(Prop::bind(title)).child(
        view()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .p(px(S6))
            .child(
                view().absolute().inset_0().bg(tokens::scrim).bind_motion(&scrim).accessibility_elements_hidden(true),
            )
            .child(
                view()
                    .w(tokens::with_text(width))
                    .max_w(relative(1.0))
                    .max_h(relative(1.0))
                    .p(px(S6))
                    .gap(px(S4))
                    .rounded(tokens::radius_lg)
                    .border(tokens::separator_width())
                    .border_color(move || theme().border)
                    .bg(move || theme().popover)
                    .shadow_lg()
                    .bind_motion(&enter)
                    .child(
                        text(title)
                            .text_size(tokens::subtitle_size())
                            .font_weight(FontWeight::MEDIUM)
                            .role(AccessibilityRole::Header),
                    )
                    .child(body)
                    .child(view().flex_row().justify_end().gap(px(S2)).child(actions)),
            ),
    )
}
