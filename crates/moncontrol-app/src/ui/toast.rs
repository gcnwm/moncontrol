//! `Toast`: transient messages (info / success / danger), mounted once per window by
//! [`toast_host`]; [`show`] pushes one from anywhere. They rise 8pt and fade in (`SLOW`);
//! leaving is a fade; under reduced motion they only fade.

use super::icon::{icon, IconName, IconSize};
use super::motion::{self, SLOW};
use super::tokens::{self, S2, S3};
use nsh_base::{theme, toast, toast_stack, Anchor, ToastManager, ToastMotion, ToastOptions, ToastStackState};
use nsh_core::{prelude::*, time::now};
use nsh_core::{GlassEffect, platform::Os};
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
}

/// Toasts waiting to be shown: pushed from anywhere, drained by the host.
#[derive(Default, Clone, PartialEq)]
pub struct Pending(pub Vec<ToastMsg>);

/// Shows a toast in every mounted host (the focused window's is the one seen).
pub fn show(tone: Tone, text: impl Into<SharedString>) {
    let text = text.into();
    log::info!("toast {tone:?}: {text}");
    global::<Pending>().update(|p| p.0.push(ToastMsg { tone, text }));
}

pub fn toast_host() -> impl IntoElement {
    let manager = stored(ToastManager::<u64, ToastMsg>::new(ToastMotion::sonner()));
    let shown = signal(Vec::new());
    let next = stored(0u64);
    let state = ToastStackState::new();
    let sync = move || shown.set(manager.with(|m| m.visible(3).map(|(id, t, s)| (*id, t.clone(), s)).collect::<Vec<_>>()));
    effect(move || {
        let pending = global::<Pending>().with(|p| p.0.clone());
        if pending.is_empty() {
            return;
        }
        untracked(|| {
            for msg in pending {
                let id = next.with(|n| {
                    *n += 1;
                    *n
                });
                let timeout = if msg.tone == Tone::Danger { 8 } else { 4 };
                manager.with(|m| m.push(id, msg, ToastOptions::timeout(Some(Duration::from_secs(timeout))), now()));
            }
            global::<Pending>().set(Pending::default());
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
        .bottom(px(16.0))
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
                    .flex_row()
                    .items_center()
                    .gap(px(S2))
                    .px(px(S3))
                    .py(px(10.0))
                    .rounded(move || tokens::radius_lg())
                    .border(tokens::separator_width())
                    .border_color(move || theme().border)
                    .bg(tokens::material_fill)
                    .when(matches!(os(), Os::MacOs | Os::Windows), |t| t.glass_effect(GlassEffect::Regular).backdrop_blur(px(24.0)))
                    .shadow_lg()
                    .transition_all()
                    .duration(move || motion::ms(SLOW))
                    .ease_out()
                    .starting_class(if motion::reduced() { "opacity-0" } else { "opacity-0 translate-y-2" })
                    .ending_class("opacity-0")
                    .child(icon(ic, IconSize::Md).text_color(move || fg()))
                    .child(text(move || item.with(|i| i.1.text.clone())).flex_1().text_size(tokens::body_size()))
            },
        ))
}
