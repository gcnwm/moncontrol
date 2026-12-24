//! `arranger`: a two-pane editor of an ordered list. The left pane holds the chosen items in
//! order, the right one the items that can be added, in sections. Items move by dragging (within
//! the left pane, from right to left, or back to the right to remove), by `+` / `×`, and by the
//! arrow keys on a row's handle. The control owns behavior only: the caller maps its data to
//! items and applies the edits ([`ArrangeActions`]).
//!
//! A drag starts once the pointer moves 4pt (so `+` / `×` still press); a ghost of the row follows
//! the pointer over both panes, an accent line marks where it lands in the left pane, and the
//! right pane lights up to take a chosen item back. Anywhere else, Escape or a lost gesture
//! returns the ghost to its row. Near a pane's top or bottom edge the pane scrolls.

use super::button::{Size, Variant};
use super::form::TextFn;
use super::icon::{IconName, IconSize, icon};
use super::icon_button::icon_btn_ref;
use super::layout::separator;
use super::motion::{self, BASE, FAST, INSTANT, PRESS};
use super::tokens::{self, ARRANGE_H, H_SM, ROW, S0, S1, S2, S3, S4, S6};
use nsh_base::theme;
use nsh_core::element::{ResponderEvent, Spring, TouchClaim};
use nsh_core::keymap::When;
use nsh_core::prelude::*;
use nsh_core::{AccessibilityActionDef, AccessibilityValue};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// What a row is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrangeKind {
    /// An item drawn as a row of the destination (a setting: icon and name).
    Row(Option<IconName>),
    /// A section header (a group title with its chevron).
    Header,
    /// A hairline.
    Separator,
    /// An empty band.
    Spacer,
}

/// A reactive label.
pub type LabelFn = Rc<dyn Fn() -> SharedString>;

/// A chosen item. Items are equal by key and kind (labels are reactive closures). A removed
/// `Row` goes back to the source with its key, a structural item to the source of its kind.
#[derive(Clone)]
pub struct ArrangeItem {
    pub key: String,
    pub kind: ArrangeKind,
    pub label: LabelFn,
}

impl PartialEq for ArrangeItem {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.kind == other.kind
    }
}

/// An item that can be added; `key` is what [`ArrangeActions::insert`] receives.
#[derive(Clone)]
pub struct ArrangeSource {
    pub key: String,
    pub kind: ArrangeKind,
    pub label: LabelFn,
}

impl PartialEq for ArrangeSource {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.kind == other.kind
    }
}

/// A titled section of the right pane (a section without items is not drawn).
#[derive(Clone)]
pub struct ArrangeSection {
    pub key: String,
    pub title: LabelFn,
    pub items: Vec<ArrangeSource>,
}

impl PartialEq for ArrangeSection {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.items == other.items
    }
}

pub struct ArrangeLabels {
    pub chosen_title: TextFn,
    pub available_title: TextFn,
    /// The left pane while it is empty.
    pub empty: TextFn,
    /// "Add {name}", "Remove {name}", "Move {name}" from an item's label.
    pub add: Box<dyn Fn(&str) -> SharedString>,
    pub remove: Box<dyn Fn(&str) -> SharedString>,
    pub move_handle: Box<dyn Fn(&str) -> SharedString>,
    /// The handle's hint (the arrow keys).
    pub move_hint: TextFn,
    /// Announced after a keyboard move: position (from 1) and count.
    pub moved_to: Box<dyn Fn(usize, usize) -> SharedString>,
}

/// Adds the source `key` at `index`.
pub type InsertFn = Box<dyn Fn(&str, usize)>;

/// The edits; indices are positions in the left pane.
pub struct ArrangeActions {
    pub insert: InsertFn,
    /// Moves the item at `from` so that it ends up at `to`.
    pub move_to: Box<dyn Fn(usize, usize)>,
    pub remove: Box<dyn Fn(usize)>,
}

/// A rectangle in page coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn of(m: &Measurement) -> Self {
        Rect {
            x: m.page.x.0,
            y: m.page.y.0,
            w: m.frame.size.width.0,
            h: m.frame.size.height.0,
        }
    }

    pub fn contains(&self, [x, y]: [f32; 2]) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Where a drag started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragSource {
    /// The left pane's item at this index.
    Chosen(usize),
    Available,
}

/// What a drop does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropTarget {
    /// An available item lands at this index of the left pane.
    Insert(usize),
    /// The dragged chosen item ends up at this index.
    Move(usize),
    /// A chosen item goes back.
    Remove,
    /// Nothing happens; the ghost returns.
    Cancel,
}

/// The drop under `pointer`: in the left pane the index is the number of row middles
/// (`row_mids`, of every chosen row, in page coordinates) above it, counted without the dragged
/// row for a move (a move to where it is does nothing); the right pane takes a chosen item back;
/// anywhere else nothing happens.
pub fn drop_target(
    pointer: [f32; 2],
    chosen: Rect,
    available: Rect,
    row_mids: &[f32],
    source: DragSource,
) -> DropTarget {
    if chosen.contains(pointer) {
        let above = row_mids.iter().filter(|m| **m < pointer[1]).count();
        match source {
            DragSource::Available => DropTarget::Insert(above),
            DragSource::Chosen(from) => {
                let to = if above > from { above - 1 } else { above };
                if to == from {
                    DropTarget::Cancel
                } else {
                    DropTarget::Move(to)
                }
            }
        }
    } else if available.contains(pointer) {
        match source {
            DragSource::Chosen(_) => DropTarget::Remove,
            DragSource::Available => DropTarget::Cancel,
        }
    } else {
        DropTarget::Cancel
    }
}

/// How close to a pane's edge the pointer scrolls it, how far per step, and how often.
const EDGE: f32 = 24.0;
const SCROLL_STEP: f32 = 8.0;
const SCROLL_EVERY: Duration = Duration::from_millis(16);

/// The edit a drop asks for.
enum Edit {
    Insert(String, usize),
    Move(usize, usize),
    Remove(usize),
}

#[derive(Clone, Debug, PartialEq)]
enum Source {
    Chosen(String),
    Available(String),
}

/// Page positions of one drag, measured when it starts.
#[derive(Default)]
struct Geometry {
    root: [f32; 2],
    chosen: Option<Rect>,
    available: Option<Rect>,
    /// The pointer's offset in the dragged row.
    grab: [f32; 2],
    /// The dragged row's top left corner, where the ghost returns.
    origin: [f32; 2],
    pointer: [f32; 2],
}

/// One pane's scroll state.
struct Pane {
    scroll: ElementRef,
    offset: Cell<f32>,
    content: Cell<f32>,
}

impl Pane {
    fn new() -> Self {
        Pane {
            scroll: element_ref(),
            offset: Cell::new(0.0),
            content: Cell::new(0.0),
        }
    }
}

#[derive(Clone, PartialEq)]
struct Ghost {
    kind: ArrangeKind,
    label: SharedString,
    width: f32,
}

struct Arranger {
    chosen: Memo<Vec<ArrangeItem>>,
    sections: Memo<Vec<ArrangeSection>>,
    labels: ArrangeLabels,
    actions: ArrangeActions,
    /// The dragged row (dimmed); stays until a returning ghost lands.
    source: Signal<Option<Source>>,
    /// A drag is under way (between grant and release, terminate or Escape).
    active: Signal<bool>,
    target: Signal<DropTarget>,
    ghost: Signal<Option<Ghost>>,
    ghost_x: AnimatedValue,
    ghost_y: AnimatedValue,
    ghost_opacity: AnimatedValue,
    ghost_scale: AnimatedValue,
    geometry: RefCell<Geometry>,
    /// Chosen rows' top and height in the left pane's content, by key.
    frames: RefCell<HashMap<String, (f32, f32)>>,
    root: ElementRef,
    left: Pane,
    right: Pane,
    remove_buttons: RefCell<HashMap<String, ElementRef>>,
    add_buttons: RefCell<HashMap<String, ElementRef>>,
    ticker: RefCell<Option<Spawned<()>>>,
    hide: RefCell<Option<Spawned<()>>>,
    owner: Owner,
}

impl Arranger {
    fn index_of(&self, key: &str) -> Option<usize> {
        self.chosen
            .get_untracked()
            .iter()
            .position(|i| i.key == key)
    }

    fn drag_source(&self) -> Option<DragSource> {
        match self.source.get_untracked()? {
            Source::Chosen(key) => self.index_of(&key).map(DragSource::Chosen),
            Source::Available(_) => Some(DragSource::Available),
        }
    }

    /// The drop under the pointer now.
    fn locate(&self) {
        let g = self.geometry.borrow();
        let (Some(chosen), Some(available), Some(source)) =
            (g.chosen, g.available, self.drag_source())
        else {
            self.target.set(DropTarget::Cancel);
            return;
        };
        let frames = self.frames.borrow();
        let offset = self.left.offset.get();
        let mids: Vec<f32> = self
            .chosen
            .get_untracked()
            .iter()
            .map(|i| {
                frames
                    .get(&i.key)
                    .map_or(f32::INFINITY, |(top, h)| chosen.y + top + h / 2.0 - offset)
            })
            .collect();
        self.target
            .set(drop_target(g.pointer, chosen, available, &mids, source));
    }

    /// Where the insertion line goes in the left pane's content, for the drop now.
    fn line_y(&self) -> Option<f32> {
        let gap = match self.target.get() {
            DropTarget::Insert(i) => i,
            DropTarget::Move(to) => match self.drag_source() {
                Some(DragSource::Chosen(from)) if to > from => to + 1,
                _ => to,
            },
            _ => return None,
        };
        let items = self.chosen.get_untracked();
        let frames = self.frames.borrow();
        match items.get(gap).or(items.last()) {
            None => Some(S1),
            Some(item) => {
                let (top, h) = *frames.get(&item.key)?;
                Some(if gap < items.len() { top } else { top + h })
            }
        }
    }

    fn place_ghost(&self) {
        let g = self.geometry.borrow();
        self.ghost_x.set(g.pointer[0] - g.grab[0] - g.root[0]);
        self.ghost_y.set(g.pointer[1] - g.grab[1] - g.root[1]);
    }

    fn start(
        self: &Rc<Self>,
        source: Source,
        kind: ArrangeKind,
        label: SharedString,
        row: ElementRef,
        event: &ResponderEvent,
    ) {
        if self.active.get_untracked() {
            return;
        }
        if let Some(hide) = self.hide.take() {
            hide.cancel();
        }
        self.ghost.set(None);
        self.ghost_opacity.set(0.0);
        self.ghost_scale.set(1.0);
        *self.geometry.borrow_mut() = Geometry {
            pointer: [event.page.x.0, event.page.y.0],
            ..Geometry::default()
        };
        self.target.set(DropTarget::Cancel);
        self.source.set(Some(source));
        self.active.set(true);
        let this = self.clone();
        spawn(async move {
            let (root, left, right, row) = (
                this.root.measure().await,
                this.left.scroll.measure().await,
                this.right.scroll.measure().await,
                row.measure().await,
            );
            if !this.active.get_untracked() {
                return;
            }
            let (Some(root), Some(left), Some(right), Some(row)) = (root, left, right, row) else {
                return;
            };
            let row = Rect::of(&row);
            {
                let mut g = this.geometry.borrow_mut();
                g.root = [root.page.x.0, root.page.y.0];
                g.chosen = Some(Rect::of(&left));
                g.available = Some(Rect::of(&right));
                g.origin = [row.x, row.y];
                g.grab = [g.pointer[0] - row.x, g.pointer[1] - row.y];
            }
            this.place_ghost();
            this.ghost.set(Some(Ghost {
                kind,
                label,
                width: row.w,
            }));
            if motion::reduced() {
                this.ghost_opacity.set(1.0);
            } else {
                let _ = this.ghost_opacity.timing(1.0, FAST, Easing::EaseOut);
                let _ = this.ghost_scale.timing(1.0 / PRESS, FAST, Easing::EaseOut);
            }
            this.locate();
        });
        let this = self.clone();
        self.ticker
            .replace(Some(set_interval(SCROLL_EVERY, move || this.edge_scroll())));
    }

    fn moved(&self, event: &ResponderEvent) {
        if !self.active.get_untracked() {
            return;
        }
        self.geometry.borrow_mut().pointer = [event.page.x.0, event.page.y.0];
        self.place_ghost();
        self.locate();
    }

    /// Scrolls the pane whose top or bottom edge the pointer is near.
    fn edge_scroll(&self) {
        let (pointer, panes) = {
            let g = self.geometry.borrow();
            (
                g.pointer,
                [(g.chosen, &self.left), (g.available, &self.right)],
            )
        };
        for (rect, pane) in panes {
            let Some(rect) = rect.filter(|r| r.contains(pointer)) else {
                continue;
            };
            let step = if pointer[1] < rect.y + EDGE {
                -SCROLL_STEP
            } else if pointer[1] > rect.y + rect.h - EDGE {
                SCROLL_STEP
            } else {
                continue;
            };
            let max = (pane.content.get() - rect.h).max(0.0);
            let next = (pane.offset.get() + step).clamp(0.0, max);
            if next != pane.offset.get() {
                pane.offset.set(next);
                pane.scroll.scroll_to(point(px(0.0), px(next)), false);
                self.locate();
            }
        }
    }

    /// Ends the drag with `target`: an edit glides the rows into place while the ghost fades;
    /// a cancel sends the ghost back to its row on a spring.
    fn finish(self: &Rc<Self>, target: DropTarget) {
        if !self.active.get_untracked() {
            return;
        }
        self.active.set(false);
        if let Some(ticker) = self.ticker.take() {
            ticker.cancel();
        }
        let source = self.source.get_untracked();
        let from = self.drag_source();
        self.target.set(DropTarget::Cancel);
        let edit = match (target, from, source) {
            (DropTarget::Insert(i), _, Some(Source::Available(key))) => Some(Edit::Insert(key, i)),
            (DropTarget::Move(to), Some(DragSource::Chosen(from)), _) => Some(Edit::Move(from, to)),
            (DropTarget::Remove, Some(DragSource::Chosen(from)), _) => Some(Edit::Remove(from)),
            _ => None,
        };
        let shown = self.ghost.get_untracked().is_some();
        let linger = match edit {
            Some(edit) => {
                self.source.set(None);
                motion::glide();
                match edit {
                    Edit::Insert(key, at) => (self.actions.insert)(&key, at),
                    Edit::Move(from, to) => (self.actions.move_to)(from, to),
                    Edit::Remove(from) => (self.actions.remove)(from),
                }
                if !motion::reduced() {
                    let _ = self.ghost_opacity.timing(0.0, INSTANT, Easing::EaseIn);
                }
                INSTANT
            }
            None => {
                if !motion::reduced() && shown {
                    let g = self.geometry.borrow();
                    let _ = self
                        .ghost_x
                        .spring(g.origin[0] - g.root[0], Spring::new(BASE));
                    let _ = self
                        .ghost_y
                        .spring(g.origin[1] - g.root[1], Spring::new(BASE));
                    let _ = self.ghost_scale.timing(1.0, BASE, Easing::EaseInOut);
                }
                BASE
            }
        };
        if motion::reduced() || !shown {
            self.ghost.set(None);
            self.source.set(None);
        } else {
            let this = self.clone();
            self.hide.replace(Some(set_timeout(
                Duration::from_millis(linger as u64),
                move || {
                    this.ghost.set(None);
                    this.source.set(None);
                },
            )));
        }
    }

    /// Focuses the `×` of `key` (or the `+` when `add`) once the next frame drew it (a row the
    /// edit brings has no view before). The frame is waited for under the arranger's owner: the
    /// row whose button was pressed may be gone with its own.
    fn focus_button(self: &Rc<Self>, key: String, add: bool) {
        let this = self.clone();
        self.owner.run(|| {
            request_animation_frame(move |_| {
                let buttons = if add {
                    &this.add_buttons
                } else {
                    &this.remove_buttons
                };
                let button = buttons.borrow().get(&key).copied();
                if let Some(button) = button {
                    button.focus();
                }
            })
        });
    }

    fn remove(self: &Rc<Self>, index: usize) {
        let items = self.chosen.get_untracked();
        let Some(removed) = items.get(index).cloned() else {
            return;
        };
        // Focus goes to the next row's ×, else the previous row's, else back to the item's +.
        let next = items
            .get(index + 1)
            .or(index.checked_sub(1).and_then(|i| items.get(i)))
            .map(|i| (i.key.clone(), false));
        // A row returns to the source of its key; a structural item to the source of its kind.
        let back = || match removed.kind {
            ArrangeKind::Row(_) => Some((removed.key.clone(), true)),
            kind => self
                .sections
                .get_untracked()
                .iter()
                .flat_map(|s| s.items.iter())
                .find(|s| s.kind == kind)
                .map(|s| (s.key.clone(), true)),
        };
        let focus = next.or_else(back);
        motion::glide();
        (self.actions.remove)(index);
        if let Some((key, add)) = focus {
            self.focus_button(key, add);
        }
    }

    fn add(self: &Rc<Self>, key: &str) {
        let sections = self.sections.get_untracked();
        let keys: Vec<String> = sections
            .iter()
            .flat_map(|s| s.items.iter().map(|i| i.key.clone()))
            .collect();
        let at = keys.iter().position(|k| k == key);
        let count = self.chosen.get_untracked().len();
        motion::glide();
        (self.actions.insert)(key, count);
        // The + stays when its item can be added again; else the focus goes to the next +, else
        // the previous one, else the new row's ×.
        let still = self
            .sections
            .get_untracked()
            .iter()
            .any(|s| s.items.iter().any(|i| i.key == key));
        if still {
            return;
        }
        let neighbour = at
            .and_then(|at| {
                keys.get(at + 1)
                    .or(at.checked_sub(1).and_then(|i| keys.get(i)))
            })
            .cloned();
        match neighbour {
            Some(k) => self.focus_button(k, true),
            None => {
                if let Some(last) = self.chosen.get_untracked().last() {
                    self.focus_button(last.key.clone(), false);
                }
            }
        }
    }

    /// A keyboard move of the item at `index` by one place.
    fn step(&self, index: usize, delta: isize) {
        let count = self.chosen.get_untracked().len();
        let Some(to) = index.checked_add_signed(delta).filter(|to| *to < count) else {
            return;
        };
        motion::glide();
        (self.actions.move_to)(index, to);
        announce_for_accessibility((self.labels.moved_to)(to + 1, count).to_string());
    }

    fn dimmed(&self, source: &Source) -> f32 {
        if self.source.get().as_ref() == Some(source) {
            0.4
        } else {
            1.0
        }
    }

    fn cursor(&self) -> Cursor {
        if self.active.get() {
            Cursor::Grabbing
        } else {
            Cursor::Grab
        }
    }
}

/// The drag gesture of a row, `source` once it starts.
fn draggable(
    row: View,
    arr: &Rc<Arranger>,
    source: Source,
    kind: ArrangeKind,
    label: LabelFn,
) -> View {
    let row_ref = element_ref();
    let (start, moved, released, lost) = (arr.clone(), arr.clone(), arr.clone(), arr.clone());
    row.element_ref(&row_ref)
        .claim_touches(TouchClaim::on_pan(
            PanActivation::default()
                .active_offset_x(px(4.0))
                .active_offset_y(px(4.0)),
        ))
        .keep_touches(true)
        .on_responder_grant(move |e: &ResponderEvent| {
            start.start(source.clone(), kind, label(), row_ref, e)
        })
        .on_responder_move(move |e: &ResponderEvent| moved.moved(e))
        .on_responder_release(move |e: &ResponderEvent| {
            released.moved(e);
            let target = released.target.get_untracked();
            released.finish(target);
        })
        .on_responder_terminate(move |_: &ResponderEvent| lost.finish(DropTarget::Cancel))
}

/// A row's content as the destination draws it.
fn content(kind: ArrangeKind, label: impl Fn() -> SharedString + 'static) -> View {
    let body = view()
        .flex_1()
        .min_w(px(0.0))
        .flex_row()
        .items_center()
        .gap(px(S2));
    match kind {
        ArrangeKind::Row(leading) => body
            .child(
                leading.map(|i| icon(i, IconSize::Md).text_color(move || theme().muted_foreground)),
            )
            .child(
                text(label)
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(tokens::body_size())
                    .number_of_lines(2),
            ),
        ArrangeKind::Header => body
            .child(
                text(label)
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(tokens::body_size())
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(2),
            )
            .child(
                icon(IconName::ChevronDown, IconSize::Sm)
                    .text_color(move || theme().muted_foreground),
            ),
        ArrangeKind::Separator => body.child(separator().flex_1()),
        ArrangeKind::Spacer => body.child(
            view()
                .flex_1()
                .min_h(px(H_SM))
                .rounded(tokens::radius_sm())
                .bg(move || theme().muted)
                .items_center()
                .justify_center()
                .child(
                    text(label)
                        .text_size(tokens::caption_size())
                        .text_color(move || theme().muted_foreground)
                        .number_of_lines(1),
                ),
        ),
    }
}

fn chosen_row(arr: &Rc<Arranger>, item: ReadSignal<ArrangeItem>, index: ReadSignal<usize>) -> View {
    let ArrangeItem { key, kind, label } = item.get_untracked();
    let handle = element_ref();
    let remove = element_ref();
    arr.remove_buttons.borrow_mut().insert(key.clone(), remove);
    let focused = signal(false);
    effect({
        let arr = arr.clone();
        move || {
            if !focused.get() {
                return;
            }
            for (keys, delta) in [("up", -1), ("down", 1)] {
                let arr = arr.clone();
                on_key_with(
                    keys,
                    KeyOptions {
                        when: When::NotEditing,
                        repeat: true,
                        for_focus: true,
                        ..Default::default()
                    },
                    move |_| arr.step(index.get_untracked(), delta),
                );
            }
        }
    });
    let source = Source::Chosen(key.clone());
    let name = label.clone();
    let move_name = {
        let (arr, name) = (arr.clone(), label.clone());
        move || (arr.labels.move_handle)(&name())
    };
    let hint = {
        let arr = arr.clone();
        move || (arr.labels.move_hint)()
    };
    let remove_name = {
        let (arr, name) = (arr.clone(), label.clone());
        move || (arr.labels.remove)(&name())
    };
    let count = arr.chosen;
    let grip = view()
        .size(px(H_SM))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(tokens::radius)
        .text_color(move || theme().muted_foreground)
        .cursor({
            let arr = arr.clone();
            move || arr.cursor()
        })
        .transition_colors()
        .duration(INSTANT)
        .ease_out()
        .hover(|s| s.bg(move || theme().foreground.opacity(0.06)))
        .active(|s| s.bg(move || theme().foreground.opacity(0.1)))
        .focus_visible(tokens::focus_ring)
        .element_ref(&handle)
        .focusable(true)
        .on_press(move || handle.focus())
        .on_focus(move || focused.set(true))
        .on_blur(move || focused.set(false))
        .accessible(true)
        .role(AccessibilityRole::Adjustable)
        .label(move_name)
        .hint(hint)
        .accessibility_value(move || AccessibilityValue {
            min: Some(1.0),
            max: Some(count.get().len() as f32),
            now: Some(index.get() as f32 + 1.0),
            ..Default::default()
        })
        .accessibility_actions(vec![
            AccessibilityActionDef {
                name: "increment".into(),
                label: None,
            },
            AccessibilityActionDef {
                name: "decrement".into(),
                label: None,
            },
        ])
        .on_accessibility_action({
            let arr = arr.clone();
            move |action: &str| match action {
                "increment" => arr.step(index.get_untracked(), 1),
                "decrement" => arr.step(index.get_untracked(), -1),
                _ => {}
            }
        })
        .child(icon(IconName::Grip, IconSize::Md));
    let row = view()
        .flex_row()
        .items_center()
        .gap(px(S2))
        .min_h(px(ROW))
        .px(px(S1))
        .rounded(tokens::radius)
        .opacity({
            let (arr, source) = (arr.clone(), source.clone());
            move || arr.dimmed(&source)
        })
        .transition_opacity()
        .duration(move || motion::ms(FAST))
        .on_layout({
            let (arr, key) = (arr.clone(), key.clone());
            move |b: &Bounds<Points>| {
                arr.frames
                    .borrow_mut()
                    .insert(key.clone(), (b.origin.y.0, b.size.height.0));
            }
        })
        .child(grip)
        .child(content(kind, move || name()))
        .child(icon_btn_ref(
            IconName::X,
            remove_name,
            Variant::Ghost,
            Size::Sm,
            false,
            Some(&remove),
            {
                let arr = arr.clone();
                move || arr.remove(index.get_untracked())
            },
        ));
    draggable(row, arr, source, kind, label)
}

fn available_row(arr: &Rc<Arranger>, item: ReadSignal<ArrangeSource>) -> View {
    let ArrangeSource { key, kind, label } = item.get_untracked();
    let add = element_ref();
    arr.add_buttons.borrow_mut().insert(key.clone(), add);
    let source = Source::Available(key.clone());
    let name = label.clone();
    let add_name = {
        let (arr, name) = (arr.clone(), label.clone());
        move || (arr.labels.add)(&name())
    };
    let row = view()
        .flex_row()
        .items_center()
        .gap(px(S2))
        .min_h(px(ROW))
        .pl(px(S2))
        .pr(px(S1))
        .rounded(tokens::radius)
        .cursor({
            let arr = arr.clone();
            move || arr.cursor()
        })
        .opacity({
            let (arr, source) = (arr.clone(), source.clone());
            move || arr.dimmed(&source)
        })
        .transition_opacity()
        .duration(move || motion::ms(FAST))
        .child(
            text(move || name())
                .flex_1()
                .min_w(px(0.0))
                .text_size(tokens::body_size())
                .number_of_lines(2),
        )
        .child(icon_btn_ref(
            IconName::Plus,
            add_name,
            Variant::Ghost,
            Size::Sm,
            false,
            Some(&add),
            {
                let arr = arr.clone();
                move || arr.add(&key)
            },
        ));
    draggable(row, arr, source, kind, label)
}

/// A pane: its title over a fixed-height card that scrolls inside.
fn pane(
    arr: &Rc<Arranger>,
    left: bool,
    title: TextFn,
    test_id: String,
    column: View,
    overlay: Option<View>,
) -> View {
    let scroller = if left {
        arr.left.scroll
    } else {
        arr.right.scroll
    };
    let arr = arr.clone();
    view()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(S2))
        .child(
            text(title)
                .px(px(S3))
                .text_size(tokens::caption_size())
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().muted_foreground)
                .role(AccessibilityRole::Header),
        )
        .child(
            view()
                .h(px(ARRANGE_H))
                // Lower where the window is (Overview's dialog in the smallest one).
                .flex_shrink(1.0)
                .min_h(px(0.0))
                .rounded(tokens::radius_lg)
                .border(tokens::separator_width())
                .border_color(tokens::card_stroke)
                .bg(tokens::card_fill)
                .overflow_hidden()
                .child(
                    scroll()
                        .flex_1()
                        .element_ref(&scroller)
                        .on_scroll(move |e: &ScrollEvent| {
                            let pane = if left { &arr.left } else { &arr.right };
                            pane.offset.set(e.offset.y.0);
                        })
                        .test_id(&test_id)
                        .child(column),
                )
                .child(overlay),
        )
}

/// The two-pane editor (module docs). `id` prefixes the test ids: `{id}-arranger`, `{id}-chosen`
/// and `{id}-available`.
pub fn arranger(
    id: &str,
    chosen: impl Fn() -> Vec<ArrangeItem> + 'static,
    sections: impl Fn() -> Vec<ArrangeSection> + 'static,
    labels: ArrangeLabels,
    actions: ArrangeActions,
) -> View {
    let arr = Rc::new(Arranger {
        chosen: computed(chosen),
        sections: computed(sections),
        labels,
        actions,
        source: signal(None),
        active: signal(false),
        target: signal(DropTarget::Cancel),
        ghost: signal(None),
        ghost_x: animated_value(0.0),
        ghost_y: animated_value(0.0),
        ghost_opacity: animated_value(0.0),
        ghost_scale: animated_value(1.0),
        geometry: RefCell::default(),
        frames: RefCell::default(),
        root: element_ref(),
        left: Pane::new(),
        right: Pane::new(),
        remove_buttons: RefCell::default(),
        add_buttons: RefCell::default(),
        ticker: RefCell::default(),
        hide: RefCell::default(),
        owner: Owner::current(),
    });
    // Escape returns a dragged row.
    effect({
        let arr = arr.clone();
        move || {
            if arr.active.get() {
                let arr = arr.clone();
                on_key_with(
                    "escape",
                    KeyOptions {
                        when: When::Always,
                        ..Default::default()
                    },
                    move |_| arr.finish(DropTarget::Cancel),
                );
            }
        }
    });

    let left_column = view()
        .p(px(S1))
        .on_layout({
            let arr = arr.clone();
            move |b: &Bounds<Points>| arr.left.content.set(b.size.height.0)
        })
        .child(each(
            {
                let arr = arr.clone();
                move || arr.chosen.get()
            },
            |i: &ArrangeItem| i.key.clone(),
            {
                let arr = arr.clone();
                move |item, index| chosen_row(&arr, item, index)
            },
        ))
        .child(when(
            {
                let arr = arr.clone();
                move || arr.chosen.get().is_empty()
            },
            {
                let arr = arr.clone();
                move || {
                    let arr = arr.clone();
                    text(move || (arr.labels.empty)())
                        .py(px(S6))
                        .px(px(S4))
                        .text_center()
                        .text_size(tokens::caption_size())
                        .text_color(move || theme().muted_foreground)
                }
            },
        ))
        .child(
            view()
                .absolute()
                .left(px(S1))
                .right(px(S1))
                .h(px(S0))
                .rounded_full()
                .bg(tokens::accent)
                .pointer_events(PointerEvents::None)
                .accessibility_elements_hidden(true)
                .top({
                    let arr = arr.clone();
                    move || px(arr.line_y().unwrap_or(0.0) - S0 / 2.0)
                })
                .opacity({
                    let arr = arr.clone();
                    move || if arr.line_y().is_some() { 1.0_f32 } else { 0.0 }
                }),
        );

    let right_column = view()
        .p(px(S1))
        .on_layout({
            let arr = arr.clone();
            move |b: &Bounds<Points>| arr.right.content.set(b.size.height.0)
        })
        .child(each(
            {
                let arr = arr.clone();
                move || {
                    arr.sections
                        .get()
                        .into_iter()
                        .filter(|s| !s.items.is_empty())
                        .collect::<Vec<_>>()
                }
            },
            |s: &ArrangeSection| s.key.clone(),
            {
                let arr = arr.clone();
                move |section: ReadSignal<ArrangeSection>, _| {
                    let title = section.get_untracked().title;
                    let arr = arr.clone();
                    view()
                        .pb(px(S2))
                        .child(
                            text(move || title())
                                .px(px(S2))
                                .py(px(S1))
                                .text_size(tokens::caption_size())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme().muted_foreground)
                                .role(AccessibilityRole::Header),
                        )
                        .child(each(
                            move || section.get().items,
                            |i: &ArrangeSource| i.key.clone(),
                            move |item, _| available_row(&arr, item),
                        ))
                }
            },
        ));
    let remove_wash = view()
        .absolute()
        .inset_0()
        .rounded(tokens::radius_lg)
        .border(px(tokens::RING_W))
        .border_color(tokens::accent)
        .bg(move || tokens::accent().opacity(0.08))
        .pointer_events(PointerEvents::None)
        .accessibility_elements_hidden(true)
        .opacity({
            let arr = arr.clone();
            move || {
                if arr.target.get() == DropTarget::Remove {
                    1.0_f32
                } else {
                    0.0
                }
            }
        });

    let ghost = dynamic({
        let arr = arr.clone();
        move || {
            let Some(Ghost { kind, label, width }) = arr.ghost.get() else {
                return view().into_element();
            };
            untracked(|| {
                view()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(width))
                    .min_h(px(ROW))
                    .flex_row()
                    .items_center()
                    .gap(px(S2))
                    .px(px(S1))
                    .rounded(tokens::radius)
                    .border(tokens::separator_width())
                    .border_color(move || theme().border)
                    .bg(tokens::card_fill)
                    .shadow_lg()
                    .bind_translate_x(&arr.ghost_x)
                    .bind_translate_y(&arr.ghost_y)
                    .bind_opacity(&arr.ghost_opacity)
                    .bind_scale(&arr.ghost_scale)
                    .pointer_events(PointerEvents::None)
                    .accessibility_elements_hidden(true)
                    .child(
                        view()
                            .size(px(H_SM))
                            .items_center()
                            .justify_center()
                            .text_color(move || theme().muted_foreground)
                            .child(icon(IconName::Grip, IconSize::Md)),
                    )
                    .child(content(kind, move || label.clone()))
                    .into_element()
            })
        }
    });

    let left_title: TextFn = {
        let arr = arr.clone();
        Box::new(move || (arr.labels.chosen_title)())
    };
    let right_title: TextFn = {
        let arr = arr.clone();
        Box::new(move || (arr.labels.available_title)())
    };
    let left = pane(
        &arr,
        true,
        left_title,
        format!("{id}-chosen"),
        left_column,
        None,
    );
    let right = pane(
        &arr,
        false,
        right_title,
        format!("{id}-available"),
        right_column,
        Some(remove_wash),
    );
    view()
        .flex_row()
        .items_stretch()
        .gap(px(S4))
        .element_ref(&arr.root)
        .test_id(&format!("{id}-arranger"))
        .child(left)
        .child(right)
        // Out of the row's flow (no gap), over both panes and unclipped by their scrolling.
        .child(
            view()
                .absolute()
                .top_0()
                .left_0()
                .pointer_events(PointerEvents::None)
                .child(ghost),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHOSEN: Rect = Rect {
        x: 0.0,
        y: 100.0,
        w: 200.0,
        h: 400.0,
    };
    const AVAILABLE: Rect = Rect {
        x: 216.0,
        y: 100.0,
        w: 200.0,
        h: 400.0,
    };
    /// Three rows 36 tall from the pane's top.
    const MIDS: [f32; 3] = [118.0, 154.0, 190.0];

    fn at(y: f32) -> [f32; 2] {
        [50.0, y]
    }

    #[test]
    fn an_available_item_lands_above_below_or_between_rows() {
        let drop = |y| drop_target(at(y), CHOSEN, AVAILABLE, &MIDS, DragSource::Available);
        assert_eq!(drop(105.0), DropTarget::Insert(0), "above the first row");
        assert_eq!(drop(140.0), DropTarget::Insert(1), "between rows");
        assert_eq!(drop(480.0), DropTarget::Insert(3), "below the last row");
        assert_eq!(
            drop_target(at(300.0), CHOSEN, AVAILABLE, &[], DragSource::Available),
            DropTarget::Insert(0),
            "an empty pane"
        );
    }

    #[test]
    fn a_move_counts_without_the_dragged_row_and_its_own_place_cancels() {
        let drop = |y, from| drop_target(at(y), CHOSEN, AVAILABLE, &MIDS, DragSource::Chosen(from));
        assert_eq!(
            drop(480.0, 0),
            DropTarget::Move(2),
            "downwards: the dragged row is not counted"
        );
        assert_eq!(drop(160.0, 0), DropTarget::Move(1));
        assert_eq!(drop(105.0, 2), DropTarget::Move(0), "upwards");
        assert_eq!(
            drop(140.0, 0),
            DropTarget::Cancel,
            "just below itself is where it is"
        );
        assert_eq!(
            drop(105.0, 0),
            DropTarget::Cancel,
            "above itself is where it is"
        );
        assert_eq!(drop(140.0, 1), DropTarget::Cancel, "its own gap above");
    }

    #[test]
    fn the_available_pane_takes_back_only_chosen_items_and_elsewhere_cancels() {
        let right = [300.0, 200.0];
        assert_eq!(
            drop_target(right, CHOSEN, AVAILABLE, &MIDS, DragSource::Chosen(1)),
            DropTarget::Remove
        );
        assert_eq!(
            drop_target(right, CHOSEN, AVAILABLE, &MIDS, DragSource::Available),
            DropTarget::Cancel
        );
        for outside in [[50.0, 50.0], [208.0, 200.0], [50.0, 520.0]] {
            assert_eq!(
                drop_target(outside, CHOSEN, AVAILABLE, &MIDS, DragSource::Chosen(0)),
                DropTarget::Cancel,
                "{outside:?}"
            );
            assert_eq!(
                drop_target(outside, CHOSEN, AVAILABLE, &MIDS, DragSource::Available),
                DropTarget::Cancel,
                "{outside:?}"
            );
        }
    }
}
