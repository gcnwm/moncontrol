//! `AlertDialog`: the platform's native confirm / multi-choice alert (focus, keyboard and
//! dismissal are the system's). Returns the chosen action id, `None` when dismissed.

use nsh_base::{alert_dialog, AlertDialogAnswer};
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
    let mut d = alert_dialog()
        .title(c.title)
        .description(c.body)
        .cancel(c.cancel.0, c.cancel.1);
    d = if c.destructive {
        d.destructive(c.confirm.0, c.confirm.1)
    } else {
        d.action(c.confirm.0, c.confirm.1)
    };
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
/// NSH 0.7.2 binds Escape directly to the button with the native cancel role (`c.cancel`).
/// Putting all explicit hardware choices in `c.actions` and using `c.cancel` for local dismissal
/// ensures Escape never transmits a physical command.
pub fn show_choices(c: ChoiceDialog) -> (AlertDialogAnswer, Option<DialogCloser>) {
    let mut d = alert_dialog()
        .title(c.title)
        .description(c.body)
        .close_on_escape(true);
    for (id, label) in c.actions {
        d = d.action(id, label);
    }
    d = d.cancel(c.cancel.0, c.cancel.1);
    let answer = d.show();
    let closer = answer.closer();
    (answer, closer)
}
