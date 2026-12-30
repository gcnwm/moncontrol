//! OS notification abstraction for Panel Protect reminders.
//!
//! Production calls go directly to `nsh_core::prelude::*` on the NSH engine thread.
//! Headless tests can inject a [`NotifierBackend`] via [`set_notifier`] to deterministically
//! exercise permission outcomes, delivery failures, notification clicks, and close calls.

pub use nsh_core::notifications::{Notification, NotificationPermission};

use nsh_core::prelude::*;
use std::sync::{Arc, RwLock};

/// Injectable notification backend used by headless tests.
pub trait NotifierBackend: Send + Sync + 'static {
    fn permission(&self) -> NotificationPermission;
    fn request_permission(&self) -> NotificationPermission;
    fn show(&self, notification: Notification) -> bool;
    fn close(&self, id: &str);
    /// Blocking wait for the next pressed notification id; returning `None` exits the pump.
    fn next_press(&self) -> Option<String>;
    /// Called on app quit so a test backend can unblock [`Self::next_press`].
    fn shutdown(&self) {}
}

static NOTIFIER: RwLock<Option<Arc<dyn NotifierBackend>>> = RwLock::new(None);

/// Replace the notification backend for the whole process (headless tests).
pub fn set_notifier(notifier: Arc<dyn NotifierBackend>) {
    *NOTIFIER.write().expect("notifier lock") = Some(notifier);
}

/// Restore the default NSH system notification backend.
pub fn clear_notifier() {
    *NOTIFIER.write().expect("notifier lock") = None;
}

fn custom_notifier() -> Option<Arc<dyn NotifierBackend>> {
    NOTIFIER.read().expect("notifier lock").clone()
}

pub async fn permission() -> NotificationPermission {
    if let Some(n) = custom_notifier() {
        return blocking(move || n.permission()).await.unwrap_or(NotificationPermission::Unavailable);
    }
    notification_permission().await
}

pub async fn request_permission() -> NotificationPermission {
    if let Some(n) = custom_notifier() {
        return blocking(move || n.request_permission()).await.unwrap_or(NotificationPermission::Unavailable);
    }
    request_notification_permission().await
}

pub async fn show(notification: Notification) -> bool {
    if let Some(n) = custom_notifier() {
        return blocking(move || n.show(notification)).await.unwrap_or(false);
    }
    show_notification(notification).await
}

pub fn close(id: impl Into<String>) {
    let id = id.into();
    if let Some(n) = custom_notifier() {
        n.close(&id);
        return;
    }
    close_notification(id);
}

pub async fn next_press() -> Option<String> {
    if let Some(n) = custom_notifier() {
        return blocking(move || n.next_press()).await.ok().flatten();
    }
    // Reminders have no action buttons. A press only opens the confirmation dialog.
    Some(next_notification_press().await.id)
}

/// Notify any injected test notifier that the app is quitting so its listener unblocks.
pub fn shutdown() {
    if let Some(n) = custom_notifier() {
        n.shutdown();
    }
}
