//! `TabStrip`: a row of exclusive views (`nsh_base::Tab`s) with one selection block sliding
//! between them: the block follows the selected tab natively (`View::follow`, `BASE`
//! ease-in-out; at once under reduced motion). When the tabs do not fit, the row scrolls sideways:
//! an edge that hides more tabs fades out (an alpha mask), and the selected tab is scrolled into
//! view when it changes.
//!
//! The strip never selects by itself: a press (click, Space or Return) calls `on_press`, and the
//! tab shown selected is the one `selected` returns (the device's value), so the block moves only
//! once the device reports the change.
//!
//! Arrow keys, Home and End do nothing here, on purpose. NSH 0.7.2's `Tabs` moves the focus with
//! them and activates the tab it reaches (automatic activation); a press here is a confirmed
//! monitor write, so the tabs are `Tab`s outside a `Tabs` list: each enabled tab is its own Tab
//! stop, with the tab role, its selected and disabled states, and its hint as its description.
//! The row carries the tab-list role and name.
//!
//! A tab can be disabled, carry a small status dot, and a hint shown as its tooltip and read by
//! screen readers as its description (a dot is never the only cue).

use super::form::TextFn;
use super::motion::{self, BASE, INSTANT};
use super::tokens::{self, DOT, FADE_W, H_SM, S0, S1, S3, TAB_MIN_W};
use super::tooltip::hint_if;
use nsh_base::{tab, theme};
use nsh_core::ColorStop;
use nsh_core::prelude::*;
use std::rc::Rc;

/// Reactive optional text.
pub type HintFn = Box<dyn Fn() -> Option<SharedString>>;

pub struct TabItem<T> {
    pub value: T,
    /// Test id (`tab-{id}`).
    pub id: &'static str,
    pub label: TextFn,
    pub disabled: Box<dyn Fn() -> bool>,
    /// A small status dot after the label.
    pub dot: Box<dyn Fn() -> bool>,
    /// Shown as the tooltip and read as the tab's description while `Some`.
    pub hint: HintFn,
}

impl<T> TabItem<T> {
    /// An enabled tab without dot or hint.
    pub fn new(value: T, id: &'static str, label: impl Fn() -> SharedString + 'static) -> Self {
        Self { value, id, label: Box::new(label), disabled: Box::new(|| false), dot: Box::new(|| false), hint: Box::new(|| None) }
    }

    pub fn disabled(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.disabled = Box::new(f);
        self
    }

    pub fn dot(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.dot = Box::new(f);
        self
    }

    pub fn hint(mut self, f: impl Fn() -> Option<SharedString> + 'static) -> Self {
        self.hint = Box::new(f);
        self
    }
}

/// The strip. `selected` is the current value (the sliding block); `label` names the tab list
/// for screen readers; `on_press` hears a press of an enabled tab (the selected one included).
pub fn tab_strip<T: Copy + PartialEq + 'static>(
    items: Vec<TabItem<T>>,
    selected: impl Fn() -> Option<T> + Copy + 'static,
    label: impl Fn() -> SharedString + 'static,
    on_press: impl Fn(T) + Copy + 'static,
) -> View {
    let refs: Rc<Vec<(T, ElementRef)>> = Rc::new(items.iter().map(|i| (i.value, element_ref())).collect());
    // Each tab's frame along the row, the viewport's and the content's widths and the scrolled
    // offset: enough to bring a tab into view and to know which edges hide more.
    let frames = signal(vec![None::<(f32, f32)>; items.len()]);
    let viewport = signal(0.0_f32);
    let content = signal(0.0_f32);
    let offset = signal(0.0_f32);
    let shown_for = stored(None::<usize>);
    let scroller = element_ref();
    let values: Vec<T> = items.iter().map(|i| i.value).collect();
    effect(move || {
        let Some(at) = selected().and_then(|v| values.iter().position(|x| *x == v)) else { return };
        let Some((x, w)) = frames.with(|f| f.get(at).copied().flatten()) else { return };
        let view_w = viewport.get();
        untracked(|| {
            if view_w <= 0.0 || shown_for.replace(Some(at)) == Some(at) {
                return;
            }
            let from = offset.get();
            let to = if x < from + FADE_W {
                Some((x - FADE_W).max(0.0))
            } else if x + w > from + view_w - FADE_W {
                Some(x + w - view_w + FADE_W)
            } else {
                None
            };
            if let Some(to) = to {
                scroller.scroll_to(point(px(to), px(0.0)), !motion::reduced());
            }
        });
    });
    let more_before = move || offset.get() > 0.5;
    let more_after = move || offset.get() + viewport.get() < content.get() - 0.5;
    // One selection block, behind the tabs, following the selected one.
    let follow = refs.clone();
    let block = view()
        .absolute()
        .top(px(S0))
        .bottom(px(S0))
        .rounded(tokens::radius_inset)
        .bg(tokens::selected_control)
        .shadow_sm()
        .pointer_events(nsh_core::PointerEvents::None)
        .accessibility_elements_hidden(true)
        .follow(move || selected().and_then(|v| follow.iter().find(|(x, _)| *x == v).map(|(_, r)| *r)))
        .style_when(move || selected().is_none(), |s| s.hidden())
        .follow_transition(move || {
            (!motion::reduced()).then(|| nsh_core::LayoutTransition::new(nsh_core::LayoutCurve::EaseInEaseOut, BASE))
        });
    let row = view()
        .role(AccessibilityRole::Tablist)
        .label(label)
        .flex_row()
        .self_start()
        .p(px(S0))
        .gap(px(S0))
        .rounded(tokens::radius)
        .bg(move || theme().muted)
        .border(tokens::separator_width())
        .border_color(tokens::control_border)
        .child(block)
        .children(items.into_iter().enumerate().map(move |(i, item)| {
            let value = item.value;
            let node = refs[i].1;
            let is = move || selected() == Some(value);
            let hint = Rc::new(item.hint);
            let (tip, has_tip, describe) = (hint.clone(), hint.clone(), hint);
            let dot = item.dot;
            let disabled = item.disabled;
            let label = item.label;
            // The tooltip belongs to a plain view around the tab (as `tooltip` does); the block
            // follows this view, the tab's own frame.
            view()
                .element_ref(&node)
                .tooltip(hint_if(move || tip().unwrap_or_default(), move || has_tip().is_some()))
                .on_layout(move |frame: &Bounds<Points>| {
                    // In the row, which sits `S1` into the scrolled content.
                    let f = (S1 + frame.origin.x.0, frame.size.width.0);
                    frames.update(|v| {
                        if let Some(slot) = v.get_mut(i) {
                            *slot = Some(f);
                        }
                    });
                })
                .child(
                    tab()
                        .test_id(&format!("tab-{}", item.id))
                        .selected(is)
                        .disabled(Prop::bind(disabled))
                        .accessibility_description(Prop::bind(move || describe()))
                        .on_press(move |_: &()| on_press(value))
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(S1))
                        .h(px(H_SM))
                        .min_w(px(TAB_MIN_W))
                        .px(px(S3))
                        .rounded(tokens::radius_inset)
                        .transition_colors()
                        .duration(INSTANT)
                        .hover(|s| s.bg(move || theme().foreground.opacity(0.05)))
                        .active(|s| s.bg(move || theme().foreground.opacity(0.1)))
                        .focus_visible(tokens::focus_ring)
                        .disabled_style(|s| s.opacity(0.5))
                        .child(
                            text(label)
                                .text_size(tokens::body_size())
                                .number_of_lines(1)
                                .text_color(move || if is() { theme().foreground } else { theme().muted_foreground }),
                        )
                        .child(when(dot, || {
                            view().size(px(DOT)).rounded_full().bg(tokens::warning).accessibility_elements_hidden(true)
                        })),
                )
        }));
    // An edge that hides more tabs fades out over `FADE_W`: an alpha mask over the viewport, so
    // it works on any surface behind the strip (NSH draws masks on macOS and Linux; Windows keeps
    // the plain clip).
    let mask = move || {
        let w = viewport.get();
        if w <= 2.0 * FADE_W {
            return Vec::new();
        }
        let edge = |more: bool| if more { transparent_black() } else { black() };
        vec![
            ColorStop::from((edge(more_before()), px(0.0))),
            ColorStop::from((black(), px(FADE_W))),
            ColorStop::from((black(), px(w - FADE_W))),
            ColorStop::from((edge(more_after()), px(w))),
        ]
    };
    // The scrolled content keeps `S1` of room around the row for focus rings; the strip takes it
    // back outside so the row itself sits on the page's spines.
    view().m(px(-S1)).child(
        scroll()
            .horizontal()
            .scrollbar(nsh_core::ScrollbarSetting::Hidden)
            .element_ref(&scroller)
            .mask_linear(deg(90.0), mask)
            .on_layout(move |frame: &Bounds<Points>| viewport.set(frame.size.width.0))
            .on_scroll(move |e: &ScrollEvent| {
                offset.set(e.offset.x.0);
                content.set(e.content_size.width.0);
            })
            // Room for the focus ring of a tab at either end, inside the scroll's clip.
            .child(
                view()
                    .flex_row()
                    .self_start()
                    .p(px(S1))
                    .on_layout(move |frame: &Bounds<Points>| content.set(frame.size.width.0))
                    .child(row),
            ),
    )
}
