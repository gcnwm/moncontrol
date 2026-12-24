//! Size, spacing, type and radius tokens, and accessors for the app's theme colors. Every raw
//! color is in `theme.json`; the per-platform choice of a token (DESIGN.md, "Platform tokens")
//! is made here, so pages never branch on the OS. A missing token falls back to `foreground`
//! so it looks wrong in review instead of panicking.

use nsh_base::theme;
use nsh_core::element::StyleRefinement;
use nsh_core::platform::Os;
use nsh_core::prelude::*;

/// Control heights.
pub const H_XS: f32 = 20.0;
pub const H_SM: f32 = 24.0;
pub const H_MD: f32 = 32.0;
/// List row height.
pub const ROW: f32 = 36.0;
/// Icon sizes.
pub const ICON_SM: f32 = 14.0;
pub const ICON: f32 = 16.0;
/// Spacing scale.
pub const S0: f32 = 2.0;
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S6: f32 = 24.0;
/// Indent per hierarchy level.
pub const INDENT: f32 = 16.0;

/// Tray panel width.
pub const PANEL_W: f32 = 320.0;
/// Main window sidebar width.
pub const SIDEBAR_W: f32 = 200.0;
/// Main window content column, widest.
pub const CONTENT_MAX_W: f32 = 760.0;
/// The narrowest fact of a [`super::facts`] row: four fit the smallest window.
pub const FACT_MIN_W: f32 = 104.0;
/// The app's own title bar band (macOS, Windows).
pub const TITLE_BAR_H: f32 = 40.0;
/// Trailing control lane of a row, widest.
pub const CONTROL_LANE_W: f32 = 280.0;
/// The label width a row keeps beside its control when text is enlarged ([`label_min_w`]).
pub const LABEL_MIN_W: f32 = 88.0;
/// Screen-position preview and its four-digit coordinate fields.
pub const PREVIEW_W: f32 = CONTROL_LANE_W;
pub const COORD_W: f32 = 52.0;
/// Both coordinate fields with their names and gaps, at the default text size.
pub const COORDINATES_W: f32 = 2.0 * (COORD_W + S4 + S0) + S2;
pub const RETICLE_SM: f32 = 14.0;
pub const RETICLE_MD: f32 = 18.0;
pub const RETICLE_LG: f32 = 22.0;
/// A row's slider and its value readout.
pub const SLIDER_W: f32 = 168.0;
pub const VALUE_W: f32 = 32.0;
/// A select's option row.
pub const OPTION_H: f32 = 28.0;
/// Popup surfaces, narrowest.
pub const POPUP_MIN_W: f32 = 160.0;
/// Dialog widths: a list to choose from, a short form.
pub const DIALOG_W: f32 = 520.0;
pub const DIALOG_SM_W: f32 = 380.0;
/// A dialog with a text box: 80 characters of its fixed-width font.
pub const DIALOG_WIDE_W: f32 = 660.0;
/// A dialog's scrolling list, tallest.
pub const DIALOG_LIST_MAX_H: f32 = 360.0;
/// A dialog's text box: this high, and lower in a small window.
pub const TEXT_BOX_H: f32 = 360.0;
/// Backdrop blur of floating surfaces over content.
pub const BLUR: f32 = 24.0;
/// The focus ring's width.
pub const RING_W: f32 = 2.0;
/// A toast hugs its content up to this width.
pub const TOAST_MAX_W: f32 = 420.0;
/// The color popover's content width and its saturation / brightness area's height.
pub const COLOR_POPOVER_W: f32 = 232.0;
pub const COLOR_AREA_H: f32 = 144.0;
/// A color slider's track and the thumbs of the color area and sliders.
pub const COLOR_TRACK_H: f32 = 12.0;
pub const COLOR_THUMB: f32 = 16.0;
/// A typed color channel's field.
pub const CHANNEL_W: f32 = 56.0;
/// A status dot (a tab's "not saved").
pub const DOT: f32 = 6.0;
/// A tab of a tab strip, narrowest (so short names still read as tabs).
pub const TAB_MIN_W: f32 = 64.0;
/// The fade over a scrolling row's edge that hides more of it.
pub const FADE_W: f32 = 24.0;
/// The arranger's two panes (Preferences, tray controls): fixed height, scrolling inside.
pub const ARRANGE_H: f32 = 400.0;

/// Control / row radius (Fluent uses the tighter tier).
pub fn radius() -> Points {
    if os() == Os::Windows { px(4.0) } else { theme().radius }
}

/// Card and panel-container radius.
pub fn radius_lg() -> Points {
    if os() == Os::Windows { px(8.0) } else { px(theme().number("radius-lg").unwrap_or(10.0)) }
}

/// The radius inside a 2pt inset of a control (segmented selection, inner fills).
pub fn radius_inset() -> Points {
    px((radius().0 - S0).max(0.0))
}

/// Small parts (badges, checkboxes): half the control radius, at least 2.
pub fn radius_sm() -> Points {
    px((radius().0 / 2.0).max(2.0).ceil())
}

/// The width of a field that holds a few digits: `at_100` at the default text size, wider as the
/// user's text grows (Windows scales text up to 225%), so the digits never clip.
pub fn with_text(at_100: f32) -> impl Fn() -> Points + Copy + 'static {
    move || px(at_100 * font_scale().max(1.0))
}

/// The least width a row leaves its label before its control moves to a line of its own: none at
/// the default text size, where every row is laid out to fit, and `at_100` scaled once the
/// user's text is larger.
pub fn label_min_w(at_100: f32) -> impl Fn() -> Points + Copy + 'static {
    move || if font_scale() > 1.0 { px(at_100 * font_scale()) } else { px(0.0) }
}

// ---- Type scale (the backend supplies SF, Segoe UI or the desktop's font) ----------------

/// Body text and control labels.
pub fn body_size() -> Points {
    px(if os() == Os::MacOs { 13.0 } else { 14.0 })
}

/// Captions: descriptions, footers, metadata.
pub fn caption_size() -> Points {
    px(if os() == Os::MacOs { 11.0 } else { 12.0 })
}

/// Fixed-width text of a text box.
pub fn code_size() -> Points {
    px(12.0)
}

/// Group titles and the title bar's page title.
pub fn subtitle_size() -> Points {
    px(if os() == Os::MacOs { 15.0 } else { 16.0 })
}

/// Large figures (the usage total).
pub fn display_size() -> Points {
    px(24.0)
}

// ---- Colors ----------------------------------------------------------------------------

/// The accent of selection and on-states: the platform's default system accent.
pub fn accent() -> AdaptiveColor {
    match os() {
        Os::MacOs => named("accent-mac"),
        Os::Windows => named("accent-fluent"),
        _ => theme().primary,
    }
}

/// Text and glyphs on an `accent` fill.
pub fn accent_foreground() -> AdaptiveColor {
    match os() {
        Os::MacOs => named("accent-mac-foreground"),
        Os::Windows => named("accent-fluent-foreground"),
        _ => theme().primary_foreground,
    }
}

/// The keyboard focus ring, drawn outside the control's border: a soft accent halo on macOS,
/// Fluent's high-contrast outer stroke (its 1pt gap shows the inner contrast) on Windows.
pub fn focus_ring(s: StyleRefinement) -> StyleRefinement {
    match os() {
        Os::MacOs => s.outline(px(3.0)).outline_offset(px(0.0)).outline_color(move || accent().opacity(0.5)),
        Os::Windows => s.outline(px(RING_W)).outline_offset(px(1.0)).outline_color(|| named("focus-outer")),
        _ => s.outline(px(RING_W)).outline_offset(px(RING_W)).outline_color(move || theme().ring),
    }
}

/// [`focus_ring`] as `focus-visible:` classes, for parts reached only by class (a color picker's
/// thumbs).
pub fn focus_ring_class() -> &'static str {
    match os() {
        Os::MacOs => "focus-visible:outline-3 focus-visible:outline-offset-0 focus-visible:outline-accent-mac/50",
        Os::Windows => "focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-focus-outer",
        _ => "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
    }
}

/// Material wash: an opaque fallback on Linux, a tint over system materials elsewhere.
pub fn material_fill() -> AdaptiveColor {
    let t = theme();
    match os() {
        Os::MacOs => t.popover.opacity(if os_version().0 >= 26 { 0.0 } else { 0.75 }),
        Os::Windows => t.popover.opacity(0.85),
        _ => t.popover,
    }
}

/// A grouped card's fill and stroke (a Fluent layer card over Mica on Windows).
pub fn card_fill() -> AdaptiveColor {
    if os() == Os::Windows { named("card-fluent") } else { theme().card }
}

pub fn card_stroke() -> AdaptiveColor {
    if os() == Os::Windows { named("card-stroke-fluent") } else { theme().border }
}

/// The main window's content pane: the window surface on macOS, a translucent layer over
/// Mica on Windows, the opaque background elsewhere.
pub fn content_fill() -> AdaptiveColor {
    match os() {
        Os::MacOs => theme().background,
        Os::Windows => named("layer-fluent"),
        _ => theme().background,
    }
}

/// The window's own fill behind sidebar and content: clear where a system material shows.
pub fn window_fill() -> AdaptiveColor {
    theme().background.opacity(if matches!(os(), Os::MacOs | Os::Windows) { 0.0 } else { 1.0 })
}

/// The highlighted item of a menu, under the pointer or the arrow keys.
pub fn menu_highlight() -> AdaptiveColor {
    match os() {
        Os::MacOs => named("accent-mac"),
        Os::Windows => theme().accent,
        _ => theme().primary,
    }
}

/// Text on [`menu_highlight`].
pub fn menu_highlight_foreground() -> AdaptiveColor {
    match os() {
        Os::MacOs => named("accent-mac-foreground"),
        Os::Windows => theme().popover_foreground,
        _ => theme().primary_foreground,
    }
}

pub fn control_thumb() -> AdaptiveColor {
    named("control-thumb")
}

pub fn control_border() -> AdaptiveColor {
    named("control-border")
}

pub fn preview_surface() -> AdaptiveColor {
    named("preview-surface")
}

pub fn preview_border() -> AdaptiveColor {
    named("preview-border")
}

pub fn preview_guide() -> AdaptiveColor {
    named("preview-guide")
}

pub fn preview_guide_active() -> AdaptiveColor {
    named("preview-guide-active")
}

pub fn preview_reticle() -> AdaptiveColor {
    named("preview-reticle")
}

pub fn preview_reticle_halo() -> AdaptiveColor {
    named("preview-reticle-halo")
}

/// A text field's fill and stroke while focused (Fluent's TextBox).
pub fn field_fluent() -> AdaptiveColor {
    named("field-fluent")
}

pub fn field_stroke_fluent() -> AdaptiveColor {
    named("field-stroke-fluent")
}

/// The platform text field's look while it has the focus: a bordered fill with the focus ring
/// (macOS, Linux), or Fluent's TextBox with an accent bottom edge and no ring (Windows).
pub fn text_field<E: Styled + Interactive>(el: E) -> E {
    match os() {
        Os::Windows => el
            .bg(field_fluent)
            .border(px(1.0))
            .border_color(field_stroke_fluent)
            .border_b(px(2.0))
            .border_b_color(accent),
        Os::MacOs => {
            el.bg(move || theme().background).border(separator_width()).border_color(control_border).focus(focus_ring)
        }
        _ => el
            .bg(move || theme().background)
            .border(separator_width())
            .border_color(move || theme().input)
            .focus(focus_ring),
    }
}

pub fn selected_control() -> AdaptiveColor {
    named("selected-control")
}

pub fn switch_off() -> AdaptiveColor {
    named("switch-off")
}

pub fn separator_width() -> Points {
    px(if os() == Os::MacOs { 0.5 } else { 1.0 })
}

/// A sidebar leaves its system backdrop visible; Linux keeps an opaque theme surface.
pub fn sidebar_fill() -> AdaptiveColor {
    theme().sidebar.opacity(if matches!(os(), Os::MacOs | Os::Windows) { 0.0 } else { 1.0 })
}

fn named(name: &str) -> AdaptiveColor {
    let t = theme();
    t.color(name).unwrap_or(t.foreground)
}

pub fn success() -> AdaptiveColor {
    named("success")
}
pub fn warning() -> AdaptiveColor {
    named("warning")
}
pub fn warning_surface() -> AdaptiveColor {
    named("warning-surface")
}
pub fn danger() -> AdaptiveColor {
    named("danger")
}
pub fn inverse() -> AdaptiveColor {
    named("inverse")
}
pub fn inverse_foreground() -> AdaptiveColor {
    named("inverse-foreground")
}
/// Behind a modal dialog: dims the window so the decision on top reads first.
pub fn scrim() -> AdaptiveColor {
    named("scrim")
}
pub fn skeleton() -> AdaptiveColor {
    named("skeleton")
}

/// Platform switch metrics (DESIGN.md, "Switch metrics").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwitchMetrics {
    pub track_w: f32,
    pub track_h: f32,
    pub thumb_w: f32,
    pub thumb_h: f32,
    pub inset: f32,
}

impl SwitchMetrics {
    /// How far the thumb moves between off and on.
    pub fn travel(&self) -> f32 {
        self.track_w - self.thumb_w - 2.0 * self.inset
    }
}

pub fn switch_metrics() -> SwitchMetrics {
    let (track_w, track_h, thumb_w, thumb_h, inset) = match os() {
        Os::MacOs => (54.0, 24.0, 32.0, 20.0, 2.0),
        Os::Windows => (40.0, 20.0, 12.0, 12.0, 4.0),
        _ => (42.0, 24.0, 20.0, 20.0, 2.0),
    };
    SwitchMetrics { track_w, track_h, thumb_w, thumb_h, inset }
}

/// The switch's off track fill.
pub fn switch_off_track() -> AdaptiveColor {
    match os() {
        Os::MacOs => named("switch-off-mac"),
        Os::Windows => named("switch-off-fluent"),
        _ => named("switch-off"),
    }
}

/// Fluent's off track outline.
pub fn switch_stroke() -> AdaptiveColor {
    named("switch-stroke-fluent")
}

/// Fluent's off knob.
pub fn switch_thumb_off() -> AdaptiveColor {
    named("switch-thumb-off-fluent")
}

/// The color of the macOS thumb's two soft shadows (the same in both appearances).
pub fn switch_thumb_shadow() -> AdaptiveColor {
    named("switch-thumb-shadow")
}

/// Whether the switch draws Fluent's outlined off track and growing thumb.
pub fn fluent_controls() -> bool {
    os() == Os::Windows
}
