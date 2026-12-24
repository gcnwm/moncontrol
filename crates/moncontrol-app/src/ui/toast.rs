//! `Toast`: transient messages (info / success / danger), mounted once per window by
//! [`toast_host`]; [`show`] pushes one from anywhere. Each hugs its text up to `TOAST_MAX_W`,
//! centered at the bottom of the window. They rise 8pt and fade in (`SLOW`); leaving is a fade;
//! under reduced motion they only fade.

use super::icon::{IconName, IconSize, icon};
use super::motion::{self, SLOW};
use super::tokens::{self, S2, S3};
use nsh_base::{Anchor, ToastManager, ToastMotion, ToastOptions, ToastStackState, theme, toast, toast_stack};
use nsh_core::{GlassEffect, platform::Os};
use nsh_core::{prelude::*, time::now};
use std::time::Duration;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Info,
    Success,
    Danger,
}

#[derive(Clone, PartialEq)]
pub struct ToastMsg {
    pub tone: Tone,
    pub text: SharedString,
    /// Already said on the setting's row in the main window ([`show_besides_row`]): only the
    /// tray panel, whose rows have no room for an error line, shows it as a toast.
    pub on_row: bool,
}

/// Which window a host belongs to: the main window leaves out toasts its rows already show.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Host {
    Main,
    Panel,
}

/// The toasts shown lately, numbered: every host shows each one once (a host remembers the last
/// number it took), so a toast reaches every mounted host, not only the first to look.
#[derive(Default, Clone, PartialEq)]
pub struct Pending {
    next: u64,
    recent: Vec<(u64, ToastMsg)>,
}

/// How many recent toasts are kept for hosts that have not taken them yet.
const RECENT: usize = 8;

/// Shows a toast in every mounted host (the focused window's is the one seen).
pub fn show(tone: Tone, text: impl Into<SharedString>) {
    push(tone, text.into(), false);
}

/// A toast for a write whose setting row shows the same error: the tray panel shows it, the main
/// window does not repeat it.
pub fn show_besides_row(tone: Tone, text: impl Into<SharedString>) {
    push(tone, text.into(), true);
}

fn push(tone: Tone, text: SharedString, on_row: bool) {
    log::info!("toast {tone:?}: {text}");
    global::<Pending>().update(|p| {
        p.next += 1;
        p.recent.push((p.next, ToastMsg { tone, text, on_row }));
        if p.recent.len() > RECENT {
            p.recent.remove(0);
        }
    });
}

pub fn toast_host(host: Host) -> nsh_base::ToastStackElement {
    let manager = stored(ToastManager::<u64, ToastMsg>::new(ToastMotion::sonner()));
    let shown = signal(Vec::new());
    let next = stored(0u64);
    let state = ToastStackState::new();
    // Toasts shown before this host was mounted are not its.
    let taken = stored(untracked(|| global::<Pending>().with(|p| p.next)));
    let sync =
        move || shown.set(manager.with(|m| m.visible(3).map(|(id, t, s)| (*id, t.clone(), s)).collect::<Vec<_>>()));
    effect(move || {
        let last = taken.get();
        let pending: Vec<ToastMsg> = global::<Pending>().with(|p| {
            p.recent
                .iter()
                .filter(|(n, m)| *n > last && !(host == Host::Main && m.on_row))
                .map(|(_, m)| m.clone())
                .collect()
        });
        if pending.is_empty() {
            return;
        }
        untracked(|| {
            taken.replace(global::<Pending>().with(|p| p.next));
            for msg in pending {
                let id = next.with(|n| {
                    *n += 1;
                    *n
                });
                let timeout = if msg.tone == Tone::Danger { 8 } else { 4 };
                manager.with(|m| m.push(id, msg, ToastOptions::timeout(Some(Duration::from_secs(timeout))), now()));
            }
            sync();
        });
    });
    set_interval(Duration::from_millis(50), move || {
        if manager.with(|m| m.advance(now(), state.is_expanded()).changed) {
            sync();
        }
    });
    // Floats over the window: it takes no room in the layout around it.
    toast_stack()
        .placement(Anchor::BottomCenter)
        .state(state)
        .absolute()
        .bottom(px(tokens::S4))
        .left(px(0.0))
        .right(px(0.0))
        .items_center()
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(each(
            shown,
            |(id, _, _)| *id,
            move |item, _| {
                let (ic, fg): (IconName, fn() -> AdaptiveColor) = match item.with_untracked(|i| i.1.tone) {
                    Tone::Info => (IconName::Info, || theme().muted_foreground),
                    Tone::Success => (IconName::Check, tokens::success),
                    Tone::Danger => (IconName::Alert, tokens::danger),
                };
                toast()
                    .transition_status(move || item.get().2)
                    .accessibility_label(move || Some(item.with(|i| i.1.text.clone())))
                    .on_dismiss_request(move || {
                        manager.with(|m| m.dismiss(&item.get_untracked().0, now()));
                        sync();
                    })
                    .test_id("toast")
                    // Hugs its content, centered, never wider than `TOAST_MAX_W` (the stack's
                    // items span the window; the toast does not).
                    .self_center()
                    .max_w(px(tokens::TOAST_MAX_W))
                    .flex_row()
                    .items_center()
                    .gap(px(S3))
                    .px(px(tokens::S4))
                    .py(px(S2))
                    .rounded(tokens::radius_lg)
                    .border(tokens::separator_width())
                    .border_color(move || theme().border)
                    .bg(tokens::material_fill)
                    .when(matches!(os(), Os::MacOs | Os::Windows), |t| {
                        t.glass_effect(GlassEffect::Regular).backdrop_blur(px(tokens::BLUR))
                    })
                    .shadow_lg()
                    .transition_all()
                    .duration(move || motion::ms(SLOW))
                    .ease_out()
                    .starting_class(if motion::reduced() { "opacity-0" } else { "opacity-0 translate-y-2" })
                    .ending_class("opacity-0")
                    .child(icon(ic, IconSize::Md).text_color(fg))
                    .child(
                        text(move || item.with(|i| i.1.text.clone()))
                            .flex_shrink(1.0)
                            .min_w(px(0.0))
                            .text_size(tokens::body_size()),
                    )
            },
        ))
}
