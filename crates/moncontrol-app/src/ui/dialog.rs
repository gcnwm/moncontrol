//! `AlertDialog`: the platform's native confirm (focus, keyboard and dismissal are the
//! system's). Returns the chosen action id, `None` when dismissed.

use nsh_base::alert_dialog;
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
