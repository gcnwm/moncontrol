# MonControl app — design foundations

The app's design standards. Every screen is composed from `src/ui/`; colors come only from
`theme.json`; sizes from `src/ui/tokens.rs`; motion durations, easings, distances and scales only
from `src/ui/motion.rs`. Platform differences live only in `src/ui/{material,tokens}.rs`, the shared
`src/ui/` controls and `theme.json` — pages never branch on the OS.

## Task

- **Primary task:** adjust brightness and panel care from the tray, in a few seconds, without
  opening anything else.
- **Secondary:** open the main window for the monitor's full setting tree (organised like its OSD),
  usage, picture modes and their profiles, and preferences.
- The subject is always *the connected monitor*. Titles and capability switches (Panel Protect)
  come from `ModelInfo`; no screen names a model.
  A model shows as series, model, suffix (`short_name`: "MPG 322UR X24" for the MSI MPG 322UR
  QD-OLED X24; "X24" is its refresh-rate tier, not the model). The brand and the panel type
  (QD-OLED, WOLED) stay out. "QD" alone stays: it tells two LCD models apart (MAG 274QRF and
  MAG 274QRF QD). The diagnostic report and the CLI give the full name.
  Many models are supported read-only; the MSI MPG 322UR QD-OLED X24 is the only writable one.

## Information architecture (mirrors the monitor's OSD)

The sidebar follows the OSD's seven top-level menus (operator, FW `.015`, 2026-11-27) so a
setting is where the user finds it on the monitor. Overview, above them, leads with the panel's
care and holds the user's quick controls (#126, #127, 2026-12-24; it reverses D1 of 2026-11-28, which had put OLED Care on Overview). ★ = the monitor
greys it out while HDR is on.

| Sidebar (EN / ZH) | OSD menu | Contents (catalog ids) |
|---|---|---|
| Overview / 概览 | — | OLED Care (time since cleaning with Clean screen, protections, total use), the monitor's status, and the user's quick controls. See "Overview" below |
| *Monitor / 显示器* (section title) | | |
| AI Navigator / AI 导航 | AI Navigator | crosshair (+ icon, color Adaptive / Custom with a color field for Custom, size, Position: a draggable screen preview with precision X/Y entries), ai_vision★, presence_sensing (read-only, "AI Care Sensor" / "AI Care 传感器", + adaptive_dim read-only), ai_brightness★ (+ level), ai_light_sensor★ ("AI 光传感器") |
| Gaming Features / 游戏功能 | Gaming Features | kvm_upstream (read-only, decoded from the evidenced bit map), mprt (shown as the OSD's "SLMB"), optix_scope★ (+ ratio), sdr_brightness_mode★, corner_uniformity, display_hdr (+ hdr_brightness, only while HDR is on), dsc, adaptive_sync, alarm_clock ("Timer", + slots, position, X/Y), refresh_rate_overlay (+ position, X/Y), screen_size |
| Modes / 模式 | Modes | The 11 picture modes as tabs (the monitor's mode selected; a press switches from the saved copy, after the switch's own confirmation by default), the current mode's picture settings as that mode shows them (brightness, contrast, sharpness, image enhancement, color temperature + RGB, low blue light, saturation, gamma, six-axis in a collapsed disclosure); title bar: Back up profiles… and a "⋯" menu (Import Gaming Intelligence profiles…, Restore profiles…) |
| Input Source / 输入源 | Input Source | input_source (read-only list), type_c_pd_charge (read-only), auto_scan |
| PIP/PBP / 画中画 / 分屏 | PIP/PBP (whole menu ★) | pip (+ size, ratio, position, X/Y), pbp (read-only) |
| OLED Care / OLED 护理 | MSI OLED Care | Panel, with Panel Protect only: time since cleaning (large figure) with Clean screen, last cleaning date, protect_notice, MonControl's Panel Protect reminders; pixel_shift; static_screen_detection (+ start, required, level); the five element detections (+ each level); auto_dim (+ speeds, level); the OSD's notice footers |
| General / 通用 | General | power_led, audio (volume, mute), rgb_led (+ brightness), OSD menu (transparency, time out, X/Y), ultra_low_power, hdmi_cec, info_on_screen |
| Preferences / 偏好设置 (gear in the sidebar's bottom bar) | — | Language; Startup and background (keep running, open at login); Updates (macOS and Windows: version and last check with Check Now, check automatically, update channel); Confirmations (confirm before switching picture mode); Quick controls (the tray arranger, title + hint); Command-line tool (moncontrol); Experimental (dev builds, eligible short-command models); Diagnostics (Diagnostic report) |

- **Short-command models** (`osd::menus_known` is false, #114–#116): their menus are unknown, so each setting has a place
  beside its nearest relative above, nothing is hidden by mode or parent value, and none of the notes, reasons or
  option names seen on the MPG 322UR QD-OLED X24 is used. A value whose meaning is unknown is shown as its number,
  a setting the monitor didn't answer for as "—". Readings (`osd::READINGS`: refresh rate, HDR state, panel
  resolution type) don't say "Change this on the monitor."
- OSD items without a catalog entry are not shown: OLED Anti-Flicker PRO, OSD Language, Navi Key,
  Service Info., Reset All, PIP Sub Input / Display Swap / Audio Swap (catalog gaps in
  `research/docs/GI_PARITY.md`). The OSD's SLMB is the catalog's `mprt` (offset 34, Gaming
  Intelligence's "MPRT"); the monitor has no separate MPRT. Mode 8 is the OSD's sRGB (read back
  2026-11-28), with canonical key `srgb`; legacy `"hdr"` is a load/CLI alias only.
- HDR and SDR grey out what the monitor does: with HDR on, the ★ settings and the picture settings
  GI's HDR path never sends (brightness, contrast, color temperature, low blue light, saturation,
  six-axis, gamma: `ModelId::refused_in_hdr`) say "Not available while HDR is on." and HDR
  brightness appears under DisplayHDR on the Gaming page, writable (also with DisplayHDR on EOTF
  Boost, as on the OSD); every other write works. In SDR only DisplayHDR is off for HDR's sake
  and HDR brightness is absent. The sRGB / Adobe RGB / Display P3 / Black-White tabs are
  switchable in SDR when status allows and a copy is saved, but stay disabled in HDR.
  AI Light Sensor can disable the three color-space modes in SDR.
  No banner says writes are off (protocol invariant 3).
- Names follow the OSD; "MSI OLED Care" drops the brand. "Gaming Features" keeps the OSD's word
  "Features" (normally a wrapper word to avoid) so the label matches the monitor.
- The OSD decides category, order, names, which children it hides with their switch and which it
  greys; the protocol decides domains, writability and side effects. `mod+1`… follow the sidebar
  (Overview, then the seven menus; Preferences 9).
- A page none of whose settings the model has says "MonControl can't read these settings on this
  model", and stays in the sidebar: hiding it would move the shortcuts. It never says that the monitor
  lacks the menu, which is unknown for most models.
- A group title that only repeats its first row's name (the switch heading the card: "AI
  Crosshair", "Optix Scope", "Static Screen Detection", "Auto DIM Control", "AI Brightness") is
  left out (`category::build_group`); titles that add something stay ("Panel", "Element
  Detection"). The Modes page's picture group is plainly "Picture": the selected tab names the mode.
- A row one level under its parent shows a short in-context label (`i18n::CONTEXT_LABELS`:
  "Reducing Level", "Starting In", "Icon", "Ratio" …); its control keeps the full label
  ("Multi Logo: Reducing Level") as its accessible name, and the tray, Preferences and dialogs use
  the full label. Segmented and icon-choice groups are named with their setting.
- Option names follow the OSD where they differ from the catalog: Screen Size's "4:3 (Forced)",
  "16:9 (Forced)", "16:10 (Forced)", "24.5\"", "27\"" (`i18n::OPTION_OVERRIDES`).

### Overview

It answers two questions at a glance: how is the panel doing, and what does the monitor run with
now? Below them it holds the few controls the user picked. One column, three cards:

1. **OLED Care**, the page's subject: the time since the last cleaning is its only large figure, with
   Clean screen beside it; under it Protections, Pixel Shift, Protect Notice and total use. Without
   Panel Protect the figure is left out; without OLED Care settings only the total use is left.
2. **Status:** HDR, input source, Adaptive-Sync, picture mode, all of equal weight.
3. **Quick controls:** the user's own list (`prefs.overview_controls`), Brightness by default. They are
   the ordinary setting rows, with the same checks, confirmations and errors. "Edit…" opens the tray's
   arranger in a dialog, without groups, separators and spaces, and with Restore default. The tray's
   list is separate.

- **Facts** (`ui::fact`: caption over value) open the page they come from; hover shows it. No chevrons:
  the sidebar is the navigation. Total use opens nothing.
- **Brightness is not repeated:** it is a fact only on read-only models, which have no quick controls.
  While HDR is on its control is HDR Brightness, unless that is in the list itself.
- **Unknown is "—":** a mode the model doesn't recognize, HDR reports that disagree, a setting the
  monitor didn't answer for. A fact the model has nothing for is left out.
- **Protections** counts switches only: "All on", "Off: Taskbar Detection", "3 off", or "2 not
  reported". What is off comes first; a silent one is never counted as on or off. It isn't a score.
- **Motion:** fact hover and press: a wash, `INSTANT`. The dialog rises and fades (`SLOW`). Values
  change without motion. Reduced motion: the dialog only fades.

## Platforms and density

- Desktop only: macOS (reference), Windows, Linux. Pointer and keyboard; compact density.
- Control height 32 (md), 24 (sm), 20 (xs); icons 16 (14 in sm controls); rows 36. These are
  minimums: controls grow with the user's text size (Windows scales text up to 225%), fields that
  hold digits widen with it (`tokens::with_text`), and the sidebar's list scrolls once it no
  longer fits.
- On macOS, the Dock icon and application menu are available while the main window is open, including when minimized or hidden. Closing it returns to tray-only mode when the app keeps running.
- Tray panel width 320; main window 960 × 680 (minimum 760 × 520), sidebar 200, content ≤ 760.
- Spacing scale 2 / 4 / 8 / 12 / 16 / 24 (`S0`…`S6` in `tokens.rs`).
- One icon family: 16 px, 1.5 stroke, round caps, `currentColor` (`assets/*.svg`); the eight
  crosshair icons are drawn in the same family.

### Platform tokens

| | macOS | Windows (Fluent 2) | Linux (GTK backend) |
|---|---|---|---|
| UI font | SF (backend default) | Segoe UI (backend default) | desktop font |
| Body / caption / subtitle / title | 13 / 11 / 15 / 20 | 14 / 12 / 16 / 20 | 14 / 12 / 16 / 20 |
| Control / container radius | 6 / 10 | 4 / 8 | 6 / 10 |
| Accent (`accent-mac`, `accent-fluent`, `primary`) | `#007AFF` / `#0A84FF` | `#005FB8` / `#60CDFF` | theme `primary` |
| Focus ring | 3pt accent halo outside the border | 2pt `focus-outer` + 1pt `focus-inner` (Fluent double stroke) | 2pt `ring` |
| Switch (track, thumb) | 54 × 24, 32 × 20 capsule, inset 2 (travel 18); filled off track `switch-off-mac`, thumb with two soft shadows | 40 × 20, 12 round (14 hover, 17 × 14 pressed), inset 4 (travel 20); outlined off track `switch-stroke-fluent`, off knob `switch-thumb-off-fluent` | 42 × 24, 20 |
| Text field (value entry) | background, hairline `control-border`, 3pt accent halo while focused | `field-fluent`, 1pt `field-stroke-fluent`, 2pt accent bottom edge, no ring | background, `input` border, 2pt `ring` |
| Slider thumb | 16 white knob, hairline, shadow | 20 ring around a 12 accent dot | 16 white knob |
| Main window | transparent, `Backdrop::Window`, hidden 40pt title bar | Mica (`Backdrop::Window`), hidden title bar, system caption buttons | system title bar, opaque |
| Sidebar | NSVisualEffectView `Sidebar`, follows window activation | Mica shows through | opaque `sidebar` |
| Cards | `card` over the window surface | `card-fluent` + `card-stroke-fluent` layer over Mica | opaque `card` |
| Floating (tray, select, tooltip, toast) | Liquid Glass (macOS 26+), tinted blur before | Acrylic window (tray, Windows 11 DWM corners match the 8 px fill), tinted blur in-window | opaque `popover` |
| Separators | 0.5pt | 1pt | 1pt |

- The title bar band (40pt) is the app's own on macOS and Windows: the sidebar half carries the
  device name, the content half the page title. Window controls' room comes only from
  `title_bar()` (`left` for traffic lights, `right` for caption buttons); the band is
  `window_drag(true)`, its controls `window_drag(false)`.
- Sidebar selection is one sliding fill (`sidebar-accent`). Windows' NavigationView draws an
  extra leading pill; the design guide forbids leading-edge selection bars, so it is left out.
- A menu's item under the pointer or the arrow keys takes the platform's highlight
  (`menu_highlight`: the accent on macOS, a quiet wash on Windows), as a select's option does.
- NSH 0.10 exposes the system accent colour; we keep the theme's platform defaults paired with their foreground tokens.
- `control-thumb` stays white in both appearances; `control-border`, `selected-control` and
  `switch-off` separate control parts from the window background.

### Switch

NSH has no native desktop switch (the mobile `nsh/switch` moved to the nsh-system-controls nshm), so desktop keeps the drawn
switch (`ui::toggle_switch` on `nsh_base::Switch`, which owns accessibility, focus and keyboard
activation; a native `NSSwitch` embedded in it would be a second focus owner), retuned to each
platform's metrics below. `ui::toggle_switch_with` takes `slow`: while true the thumb and track move
in `BASE` (a write that failed, the value returning), else in the platform's own duration.

### Switch metrics (2026-11-28)

Values in `tokens::switch_metrics()` (track, thumb, inset; travel = track − thumb − 2 × inset):

| | Track | Thumb | Inset | Travel | Colors |
|---|---|---|---|---|---|
| macOS | 54 × 24, full radius | 32 × 20 capsule (radius 10) | 2 | 18 | off `switch-off-mac` (light black 9.8%, dark white 9.8%); on `accent-mac`; thumb `control-thumb` with shadows (0, 3) blur 12 and (0, 1) blur 2, each 10% black |
| Windows | 40 × 20, radius 10 | 12 round; 14 × 14 on hover; 17 × 14 pressed | 4 | 20 | off: 1pt stroke `switch-stroke-fluent`, fill `switch-off-fluent`, knob `switch-thumb-off-fluent`; on: fill and stroke `accent-fluent`, knob `accent-fluent-foreground`; color changes in `CONTROL_FASTER` 83 ms, the knob slides in `FAST` |
| Linux | 42 × 24 | 20 | 2 | 20 | off `switch-off`; on `primary` (unchanged) |

- **macOS** — measured on this host, macOS 27.2.1 (build 26B8132); the task asked for macOS 26, and
  this is the same Liquid Glass control generation, not witnessed on 26. Method: a layer-tree dump of
  AppKit's `NSSwitch` (`.regular`) in an offscreen window: frame 54 × 24 for every `controlSize`;
  track layer radius 12, off fill black 9.8% (light) / white 9.8% (dark); thumb layers 32 × 20,
  radius 10, at x 2 (off) / 20 (on), white, shadows (0, 3) blur 12 10% black and (0, 1) blur 2 10%
  black. The window couldn't become key, and AppKit draws the inactive on-state without the accent
  (an extra 4.7% layer), so the on fill is `controlAccentColor` (measured `#007AFF` light; dark
  `#0A84FF` kept from the existing tokens). On / off motion was not measured (the switch is a
  SwiftUI-hosted control; its animation isn't readable from a non-key offscreen window): kept `FAST`
  ease-in-out.
- **Windows** — microsoft-ui-xaml `main`,
  [`ToggleSwitch_themeresources.xaml`](https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/CommonStyles/ToggleSwitch_themeresources.xaml)
  (OuterBorder 40 × 20, knob 12 / hover 14 / pressed 17 × 14, `KnobTranslateTransform` X = 20, brush
  keys ToggleSwitchFillOff = ControlAltFillColorSecondary, StrokeOff = ControlStrongStrokeColorDefault,
  KnobFillOff = TextFillColorSecondary, FillOn = AccentFillColorDefault, KnobFillOn =
  TextOnAccentFillColorPrimary; color and size changes over ControlFasterAnimationDuration) and
  [`Common_themeresources_any.xaml`](https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/CommonStyles/Common_themeresources_any.xaml)
  (the color values; ControlFasterAnimationDuration 0.083 s, ControlFastOutSlowInKeySpline 0, 0, 0, 1).
  The knob slides in `FAST` (Fluent uses RepositionThemeAnimation, system timing, not in XAML). NSH's
  switch changes a part's size at once (a width does not transition), so the knob's grow on hover and
  press jumps rather than animating. A part has one transition duration, so the knob's own color change runs at `FAST` with its slide; only the track recolors in 83 ms. Not seen on a Windows host.

## Layout

```
┌────────────────┬───────────────────────────────────────────────┐
│ ● ● ●          │ Gaming Features                      [— ▢ ✕] │  40pt title bar band
│ MPG 322UR X24  │                                               │
│ ◉ Overview     │  Optix Scope                                  │  group title (sm, medium, header)
│ Monitor        │  ┌─────────────────────────────────────────┐  │
│ ▣ AI Navigator │  │ Optix Scope                     [●   ]  │  │  form group (radius-lg, card, hairline)
│ ▣ Gaming …  ◀  │  │ Not available while HDR is on.          │  │
│ ▣ Modes        │  │─────────────────────────────────────────│  │  inset separator from the label lane
│ …              │  │ Scope ratio                  [x1.5 ▾]   │  │
│ [⚙] [▦]        │  └─────────────────────────────────────────┘  │  bottom bar: Preferences, Components (debug)
└────────────────┴───────────────────────────────────────────────┘
```

- **Sidebar:** the destination list fits the 520pt minimum at default text size and scrolls when
  larger text makes it taller; Preferences is the gear in the bottom bar pinned under it (selected fill while
  shown, named "Preferences", `nav-preferences`), with the debug gallery's grid beside it.
- **Title band actions:** a page's commands sit at the trailing end of the band
  (`material::title_actions`, `window_drag(false)`); on Windows the band's own insets keep them
  clear of the caption buttons. They cross-fade with the page title.
- **Form group:** title → card `S2`; card → footer `S1`; group → group `S6`. Rows: min height
  `ROW`, `S3` horizontal / `S1` vertical padding; separators drawn once by the card, inset by `S3`.
- **Row lanes:** icon slot · label + description (`flex-1`, `min-w-0`, two lines) · control lane
  (≤ 280; sliders `SLIDER_W`, value readout `VALUE_W`, tabular, end-aligned). The value readout is
  an editable button: a click, Return or Space opens a field of the same box (`VALUE_W` × `H_XS`);
  Enter or blur commit, Escape cancels; focus returns to the readout after Enter and Escape,
  including after the write that Enter asks for. The write spinner takes
  no lane: on a slider it stacks with the number in the value readout, elsewhere it is an overlay
  just before the control (`ui::busy_overlay`, `S2` gap, vertically centered), so a write never
  moves the control or the label.
- **Control by domain** (`controls::control`): Bool → switch; Enum ≤ 3 short options →
  segmented (falls back to a select when it does not fit); other Enum → select; Range / Position /
  Color → slider + value. Crosshair X/Y → `position_picker`; crosshair icon → `icon_choice`; timer slot durations → `number_field`.
- Indentation (`INDENT`) only for a real level: a detection's reducing level under it.

### Value entry

A continuous slider's number can be typed (`value_entry::value_readout`). **Rule:** only a slider
whose range spans more than 10 steps (`max - min > 10`, `value_entry::editable`) gets it: Brightness,
Contrast, Saturation, Volume, six-axis, R / G / B channels, AI Brightness level, HDR Brightness,
every X / Y position (OSD items, crosshair, PIP), the timer's minutes and seconds. A level-style slider (Sharpness 0–5, OSD Transparency 0–5,
the Reducing Levels) keeps a plain number (`value_entry::static_readout`): not a button, not
focusable; its slider's arrow keys reach every level in a few steps. The field shows the number in the row's
display units (value + `ui_offset`), selected so typing replaces it; only digits (and a leading
minus where the range has negatives) are taken. Enter or leaving the field commits; Escape
cancels. The write is the slider's own (`Store::set_setting`), so the optimistic value, spinner,
error row and verify are unchanged. A disabled row's readout cannot be pressed or focused.

**Validation: clamp.** A typed number outside the range is held to the nearest end. It is what
NSH's own `NumberInput` (and the app's `number_field`) do on Enter / blur, and WinUI's NumberBox
coerces out-of-range values to Minimum / Maximum; a slider dragged past its end stops at the end,
so the typed value behaves like the slider; the clamped value is shown and written at once, so
the result is visible; an error state would need a hint line that the 32pt field and the tray's
fixed-height rows have no room for. The whole entry is clamped: the field caps input only at 6
characters, never at the range's width. Empty or non-integer text = cancel; equal to the value
the field opened with = no write, even if a refresh changed the value meanwhile; never an
out-of-domain value.

**Aim.** Opening the field captures the displayed monitor (path, serial) and, for a mode-scoped
setting, the picture mode. If either changed by the commit, nothing is written and the
"monitor or its picture mode changed" toast says so.

## States

| State | Presentation |
|---|---|
| Loading (first read) | Skeleton rows |
| Not connected | Empty state + Retry |
| Held by Gaming Intelligence | Error line at the bottom of the panel |
| HDR on | No banner; writes work except `ModelId::refused_in_hdr` rows (★ items and the picture settings GI's HDR path never sends), which are disabled with "Not available while HDR is on."; HDR brightness appears under DisplayHDR on the Gaming page and is writable (also under EOTF Boost); the four modes stay disabled; the PIP/PBP page explains the whole menu is off |
| Child of a switch disclosure (`osd::DISCLOSURES`: AI Crosshair's settings, AI Care Sensor's Adaptive Dim, Static Screen Detection's, each detection's level, Auto DIM's) | **Hidden** while the switch is off (the region closes), shown one level in while it is on: never greyed; Adaptive Dim remains read-only |
| Protocol parent gate closed (`ModelId::parent_gates`, `available == false`) on a row outside a disclosure | Row stays visible and disabled; description becomes "Turn on {parent} to change this." |
| Setting the current picture mode leaves out (`osd::hidden_in_mode`: FPS → Saturation; Black-White → Saturation, six-axis; sRGB / Adobe RGB / Display P3 → Contrast, Low Blue Light, Saturation, six-axis; AI Light Sensor on → Contrast, Color Temperature (+ RGB), Low Blue Light) | **Hidden** on the Modes page only; elsewhere the usual availability (greyed with the reason) |
| Child of an HDR disclosure (`osd::HDR_DISCLOSURES`: HDR Brightness under DisplayHDR) | **Hidden** while HDR is off (the region closes), shown one level in while HDR is on; the parent row stays, greyed in SDR |
| Ungated child of an off switch outside a disclosure (scope ratio, …) | Stays usable, as on the OSD |
| Custom-only field (custom RGB, X/Y) | Appears when its selector is Custom (glide + fade) |
| Read-only (catalog `Blocked`) | Muted value; "Change this on the monitor." + the catalog's risk note |
| Read-only and unavailable (`Blocked`, `available == false`) | "—" instead of a value (the monitor may not have reported one) + the known reason, else "Not available right now."; no input is marked current |
| Cleaning | Writes disabled, countdown line, "Screen is back" button |
| Writing | The control shows the value just asked for (`Store::shown_value`; device truth stays in `value` for gates and availability) and a spinner appears after 150 ms: in the slider's value readout (the number fades out, the spinner in) or as an overlay before the control. No layout shift, neighbours stay usable. Ends when the verified read-back arrives (same update) |
| Write failed (error, refused, mismatch) | The value returns (`BASE`), the row's description line becomes the error in danger color (role Alert; "Couldn't change this. {reason}", or the mismatch text), and the danger toast shows only in the tray panel (its fixed-height rows have no room for the line); the main window does not repeat the row's error as a toast. The row error clears when the row's next write starts. A user cancel and the app-wide write block leave no row error |
| Busy | "Talking to the monitor…" toast only for a second action while a write (or a mode switch) is in flight; the action is dropped. A write requested during a background read (refresh, update re-read, tick) waits for its turn silently, showing the asked value and spinner |
| Verification mismatch | The row error; the danger toast only in the tray panel |
| Reconnecting (after a write or mode switch, the monitor drops off or the read-back fails or mismatches) | The last values stay; rows and mode tabs are disabled (no reason line, no banner); the asked value and spinner stay on the row or the modes strip; re-reads at 1/2/4/8 s, reads only; ends at the first good read; on give-up the normal failure and not-connected states; a switch whose recovery read shows the mode unreached gets the toast "Couldn't switch to {mode}. {reason}", a reached one is a success |
| Capability not supported by the model | The control is hidden |
| Panel Protect reminder due | Banners on Overview, OLED Care & tray ("Review reminder") + session-scoped OS notification opening the native decision dialog (explicit `Run Panel Protect`, optional `Later`, explicit `Cancel`; native `Dismiss` bound to Escape with zero HID writes) |
| Optional CLI install (Preferences) | Install status, target path, `PATH` tip, conflict banner, Install / Uninstall (a stale copy offers Update and Uninstall side by side) |
| Linux desktop without a tray | The main window opens at every launch; closing it quits unless "Keep running after the window closes" is on |

Copy for descriptions comes from the catalog notes first (protocol truth), then the OSD's notices
as group footers ("Reducing effect depends on Brightness or DisplayHDR."), else nothing.

### Live state and hotplug

- While a main window or tray panel is visible, read the monitor's state every 2 s, including
  when another app has focus. This active OSD/hotplug watcher pauses when hidden/tray-only or
  backgrounded on macOS; there are no high-frequency daemon watch polls then. The existing
  60 s usage timer still refreshes, counts monitor on-time and auto-backs up SDR state.
  Linux uses window visibility even if its app lifecycle reports Background.
- Disconnected visible windows enumerate with a 1 / 2 / 3 s capped backoff. Display topology
  changes and wake events request only a bounded enumeration burst at 0 / 1 / 3 s, even hidden;
  Dock/taskbar work-area changes are not topology changes. Returning to a visible window
  refreshes immediately.
- OSD/HDR updates use the existing controls, availability, accessible names and SDR-only
  auto-backup. No new banners, focus moves, notifications or motion are introduced. Existing
  motion tokens and reduced-motion behavior apply unchanged.
- An unplug within 15 s of a write keeps the existing read-only Reconnecting protection;
  an empty topology hint never aborts an active recovery.

## Keyboard

- Tray panel Tab order: Clean → Open app → Quit → Mode → each control. Escape closes the panel.
  On macOS the panel takes the keyboard without activating the app (a non-activating panel),
  so an open main window stays behind the app the user is in; Open app activates it.
- Slider: arrows ±1, PageUp / PageDown ±10. A held key previews each step and commits once on release or focus loss; a drag or held key keeps the monitor and mode of its first preview, and a commit after either changed is dropped with a toast.
- Crosshair position preview: one Adjustable focus stop. Arrows move ±1 pixel;
  Shift+Arrow moves ±100, PageUp / PageDown moves Y −100 / +100. Screen coordinates use a
  top-left origin (Y increases down). Escape cancels a drag without writing. X/Y precision
  readouts open the same typed entry as sliders; Enter or blur commits, Escape cancels.
  Screen readers hear the localized name, instructions and “X …, Y …”. The numeric range
  tracks X (`min`/`max`/`now` for Windows UIA `RangeValue`); the full X/Y pair is exposed in
  value text and in the Windows description. Increment/decrement actions move X by one.
  Disabled previews and readouts cannot be focused or edited.
- Value readout: focusable in Tab order after its slider; Return / Space opens the field; Enter
  commits, Tab commits and moves on, Escape cancels (focus back to the readout after Enter and
  Escape, also after a write). Accessible name "Brightness, 70, edit"; the field is named with
  the setting.
- A control keeps focus across its own write (pages rebuild only when the connected model,
  connection or loading state changes).
- Main window: arrow keys move through the sidebar; `mod+1` … `mod+9` open its pages in order.
- Application menu (`src/app_menu.rs`; macOS's menu bar), every item in the app's own language:
  - MonControl: About, Check for Updates…, Preferences… (⌘,), Hide, Hide Others, Show All, Quit.
  - File: Import Gaming Intelligence profiles…, Back up profiles… (disabled while there are
    none), Restore profiles…; each opens Modes and starts there.
  - Edit: the standard editing items. View: Toggle Full Screen.
  - Go: the sidebar's pages with `mod+1` …, the one shown checked.
  - Window: Minimize, Zoom, Close. Help: website, Report an Issue….
- Quick controls arranger: Tab reaches each tray row's handle and `×`, then each `+`; Enter or Space
  presses `+` / `×`. A handle (Adjustable, "Move {name}", hint "Use the up and down arrow keys to
  move") moves its row with ↑ / ↓ (also the increment / decrement actions) and announces "Moved to
  position n of m"; the moved row keeps the focus on its handle. After `×` the focus goes to the
  next row's `×`, else the previous row's, else (an empty pane) the removed item's `+`; after a `+`
  whose item leaves "Available", to the next `+`, else the previous one. Escape cancels a drag.
- Dialogs return focus to the control that opened them.
- Every icon-only button has an accessibility label, also shown as its tooltip.

The tray header stays visible while the quick controls and footer scroll together when they exceed the popup height. The tray's Clean screen confirms in place: the first press turns the icon into a short primary "Confirm" button with no icon or tooltip (anything wider pushes Open and Quit out of the header), the second starts Panel Protect, and an unanswered arm folds back after 4 s. It uses no native dialog, which would be a sheet of the popup and close with it. In Preferences, the quick controls are arranged in two panes: "In the tray" (drawn as the tray draws it, in its order) and "Available" (layout items, then the remaining settings by OSD page).

## Quick controls (default)

`brightness`, `sdr_brightness_mode`, `low_blue_light`, `auto_dim`, `static_screen_detection`
(ids missing from the model's catalog are skipped):

- brightness is the most used control;
- SDR brightness mode and Auto DIM decide the OLED's overall brightness behaviour;
- static screen detection is the care feature most often turned off temporarily;
- low blue light is the common evening switch;
- volume is deliberately not a default.

### Layout of the tray list (`src/quick.rs`)

- `prefs.quick_controls` (storage key `prefs_v1`, unchanged) holds setting ids and structural
  tokens `@group:<n>`, `@separator:<n>`, `@spacer:<n>`; `<n>` is the smallest unused positive
  number of its kind, so every entry is a unique key (rows, and a group's collapse state in
  `collapsed_groups` / `expanded_groups`, by its token). There is no migration and the default
  list is unchanged.
- Older versions skip every id outside the catalog, so a downgrade shows the settings and drops
  the structure. Ids the connected model lacks (another monitor's settings) and unknown `@…`
  tokens are not shown but keep their place; edits map the shown position back to the stored one.
- A group is named after the OSD menu of the first setting below it (up to the next group;
  separators and spaces skipped), so its name changes when the list is reordered; with no setting
  below it, it is "Group" in Preferences and not drawn in the tray. Moving a group header moves only
  the header: the items it leaves join the group above.
- The tray draws a group as a disclosure the user collapses (remembered); a collapsed group shows
  only its header. Separators and spaces at the start or end of the list or of a group are not
  drawn, and a run of separators is drawn as one. The popup's height (`quick::panel_height`)
  counts each entry as drawn: setting 44, group header 32, separator 17, space 24, on a 124 base,
  between 200 and 560.

### The arranger (Preferences)

- Two fixed-height panes (`ARRANGE_H` 400) side by side, each scrolling inside, so both stay in
  view and a drag from right to left is short. "In the tray" is drawn like the tray (icon + name
  for a setting, a group title with its chevron, a hairline, a muted "Space" band): it is the
  preview, there is no other. Each row has a grip handle and `×`; "Available" rows have `+`, its
  Layout section's Group, Separator and Space can be added again and again.
- Drag: a row starts dragging after 4pt (so `+` and `×` still press); a ghost follows the pointer
  above both panes; over "In the tray" an accent line marks the drop, over "Available" a chosen
  row lights the pane up as "remove". Dropping in "Available" removes the item (it returns to its
  OSD place: "Available" is always in OSD order). Anywhere else, or Escape, sends the ghost back.
  Within 24pt of a pane's top or bottom edge the pane scrolls.
- Removing a group forgets its collapse state.
- **Updates** (macOS and Windows only, after Startup and background): "Version {v}" with "Last
  checked {when}" (relative, follows the minute tick) or "Not checked yet" and a Secondary Sm
  "Check Now" (its outcome shows in NSH's own update prompt); "Check automatically" Off / Daily /
  Weekly and "Update channel" Stable / Development as `ui::segmented`, the channel's hint below
  it. Neither choice starts a check. The section shows the last check's time, not its result:
  NSH reports no result to the app.
- **Preferences stays an in-window page**, not a separate Settings window: the app has one window,
  the sidebar gear and ⌘, already lead there, and a tray app has no Settings-window convention to
  follow on Windows and Linux.

## Motion

Tokens (`src/ui/motion.rs`): `INSTANT` 120 ms, `FAST` 180, `BASE` 240, `SLOW` 360,
`SLOWER` 500. Easing: ease-out entering, ease-in-out moving, ease-in leaving, soft settle
`cubic-bezier(0.22, 1, 0.36, 1)` for presses. Distances 4 / 8 / 16. Press scale 0.97, icon
buttons 0.95. Reduced motion: `nsh_core::prelude::reduce_motion()`.

### Motion inventory

| Screen | Change | Motion | Reduced motion |
|---|---|---|---|
| All | Button / icon button hover, press | Wash `INSTANT` ease-out; press scales to 0.97 (icon 0.95), `FAST` soft settle | Wash kept, no scale |
| All | Switch | macOS and Linux: thumb slides, track recolors, `FAST` ease-in-out. Windows: track and knob colors `CONTROL_FASTER` 83 ms ease-out, knob slides `FAST`; knob grows 12 → 14 hover, 17 × 14 pressed (at once). A value returning after a failed write uses `BASE` | Instant |
| All | Segmented / icon choice | One selection block slides, `BASE` ease-in-out | Instant |
| All | Select / menu opens | Grows from the trigger sliding 8pt, `SLOW`; closes `BASE` | Fade, `INSTANT` |
| All | Dragging a slider | None (value changes many times a second) | Same |
| AI / Gallery | Position preview drag | Reticle and alignment hairlines follow the pointer instantly; halo fades `FAST`, reticle grows by inverse `PRESS` `FAST`; disabled opacity `FAST` | Instant halo/opacity; no scale |
| AI / Gallery | Position commit / failure | Release writes only changed axes, X then Y, each planned and verified; readouts use existing per-axis delayed spinners. Failure returns to the last verified position instantly; row alert expands `BASE` and fades `FAST` | Instant, static spinner |
| All | Slider value readout → field | Readout: hover wash `INSTANT`, press 0.97 `FAST` soft settle. Field appears in place at once (no fade: the number keeps its place, a fade would flicker it); leaves at once, the asked value then follows the Writing line | Same, no press scale |
| All | Write → done | The control shows the asked value at once. Slider: after 150 ms the readout's number fades out and the spinner fades in (`FAST`), both back when the read-back lands. Others: an overlay spinner before the control fades in after 150 ms, `FAST`, and out `FAST` (a write shorter than 150 ms shows no spinner). Nothing shifts | Spinner static, no fades |
| All | Write failed | The value returns with `BASE` ease-in-out (slider thumb, segmented block, switch via `slow`; select, icon choice and the readout number have no motion and change at once); the row's error line expands (`LayoutAnimation` `BASE`) and fades in `FAST`; the danger toast as below | Jumps back, error appears at once |
| All | Gated row enables / disables | Opacity and color transition, `FAST` | Instant |
| All | OSD / HDR state sync and monitor attach / detach | Existing value, gated-row and connection-state updates only; no added motion or focus changes | Existing instant/static alternatives |
| All | Reconnecting (rows disabled, spinner kept) | No new motion: the gated-row opacity `FAST` and the Writing spinner | Instant; spinner static |
| All | Custom-only field appears / leaves | `LayoutAnimation` `BASE` + fade in `FAST` | Instant |
| All | Banner (HDR, error, cleaning, reminder) appears | `LayoutAnimation` expands, fades in `FAST` | Appears at once |
| All | Toast ("Talking to the monitor…" only for a second action during a write) | Rises 8pt and fades in, `SLOW`; leaves `BASE`. Hugs its text (≤ `TOAST_MAX_W` 420), centered at the bottom of the content pane (the main window) | Fade, `INSTANT` |
| All | Switch disclosure: children appear / leave with their switch | `Collapsible` reveal: the clipped height springs open and shut (response `BASE`, critically damped); what follows moves with it; content leaves once closed | Instant |
| All | Disclosure opened / closed by the user | Same reveal; the chevron turns right → down, `BASE` ease-in-out; the header (a group title, no fill at rest) washes faintly on hover, `INSTANT` | Instant |
| All | Tab strip selection moves (once the device reports the new value) | One selection block slides to the tab (`View::follow`, `BASE` ease-in-out); the row scrolls the selected tab into view, animated | Instant; scroll jumps |
| All | Tab strip overflow edge fades | Native `Scroll` fading edges (`FADE_W` 24) grow with the content beyond each edge on all three desktops; no motion of their own | Same |
| All | Color popover opens / closes | Grows from the swatch sliding 8pt from 0.97, `SLOW` ease-out; leaves `BASE` ease-in (Done, a press outside or the swatch commit; Escape drops the draft); focus returns to the swatch | Appears at once |
| Main | Sidebar selection changes | One selection background slides, `BASE` ease-in-out | Instant |
| Main | Bottom-bar gear / grid hover, press, selected | Wash `INSTANT`; press 0.95 `FAST` soft settle; selected takes the sidebar fill | Wash kept, no scale |
| Main | Title band actions change with the page | Cross-fade with the title, `FAST` | Instant |
| Main | Page changes (siblings) | Content cross-fades, `FAST`; title in the bar swaps by fading, `FAST` | Instant |
| Main | Timer duration labels change | New label fades in rising 4pt, `BASE` | Replaced in place |
| Main | Edit durations dialog | Rises 10pt from 0.97 while the scrim fades, `SLOW`; leaves `BASE` | Fade, `INSTANT` |
| Main | Mode switching (tab pressed) | The switch's native confirmation; an overlay spinner before the strip fades in after 150 ms, `FAST`; the selection block slides to the new mode once the monitor reports it, `BASE` ease-in-out | Spinner static; block jumps |
| Preferences | Confirm-before-switching toggle | Existing `ui::toggle_switch` hover wash and thumb/track `FAST` transition (Windows recolors `CONTROL_FASTER`); persisted state updates immediately, no extra motion | Instant, checked state unchanged |
| Preferences | Arranger: drag starts | Source row fades to 0.4, `FAST`; ghost appears with the popup shadow, fades in and scales to 1/`PRESS`, `FAST` | No scale, opacity at once |
| Preferences | Arranger: insertion line, remove highlight | Follow the pointer, no animation (like dragging a slider) | Same |
| Preferences | Arranger: drop (insert / move / remove), `+` / `×`, keyboard move | `glide()`: layout animation `BASE` ease-in-out; ghost fades `INSTANT` | Instant |
| Preferences | Arranger: invalid drop, Escape | Ghost springs back to its row with a `BASE` spring, then disappears | Disappears at once |
| Preferences | Arranger: handle hover, press | Wash `INSTANT`; `+` / `×` are icon buttons (wash, press 0.95 `FAST`) | Wash kept, no scale |
| Tray | Group collapse / expand | Existing `ui::disclosure`: spring `BASE`, chevron turns `BASE` | Instant |
| Preferences | Updates: Check Now, check automatically, update channel | Existing `ui::btn_with` (wash, press) and `ui::segmented` (block slides `BASE`) motion; the "Last checked" line changes with the minute tick, no new motion | Instant |
| Preferences | Open at login toggle | Existing `ui::toggle_switch` motion; shows the asked value at once, disabled until the system answers; a value the system refused returns with `BASE` (`slow`). The approval banner expands like any banner (`LayoutAnimation`, fade `FAST`) | Instant; banner appears at once |
| Preferences | Experimental switch | The knob slides on only once the warning is confirmed; it slides back by itself when a read-back differs, with a toast. The section appears with the model, without motion | `INSTANT` |
| Preferences | Diagnostic report dialog | Rises and fades like the durations dialog (`SLOW`, leaves `BASE`); a spinner turns while the monitor is read, its count changes in place; the text fades in once, `FAST`. The dialog keeps its size, and the note under the text swaps in place | Fade, `INSTANT`; spinner static |
| Main | Safe saved switch confirmation | Native 3-button alert (Apply / Apply & don't ask again / Cancel); system focus and presentation. Opt-out skips only safe saved switches; risky effects, offers and changed plans always ask | System reduced-motion behavior |
| Main | Modes page: a mode's hidden settings leave / return as the mode changes | Rows come and go with the read (no motion: they change with the whole page's data) | Same |
| OLED Care / AI Navigator | Switch disclosure children appear / leave (including AI Care Sensor's read-only Adaptive Dim) | `Collapsible` reveal (see All) | Instant |
| Main | Import / backup / restore preview list | Rows enter one by one, 30 ms apart, rising 8pt, `SLOWER` | Appear at once |
| Panel | Panel content appears | Fades in rising 4pt, `SLOW` ease-out | Appears at once |
| Panel | HDR badge appears / leaves | Fades in, scale 0.9→1, `BASE`; leaves `FAST` | Instant |
| Panel | Usage time ticks each minute | New figure fades in rising 4pt, `BASE` | Replaced in place |
| Panel | Panel height follows its content | `LayoutAnimation`, `BASE` | Jumps |
| Panel | First load | Skeleton breathes; content cross-fades in, `FAST` | Skeleton static |

## Components added in round 2 (`src/ui/`)

| Component | Wraps | Notes |
|---|---|---|
| `position_picker::position_picker` | Core responder `View`, dynamic SVG, `value_readout_with` | Pure component returning preview and coordinate slots; catalog bounds set the aspect ratio (3840:2160). Draft-only until release, terminate/Escape cancels. Appearance follows icon, size and optional custom RGB (dark colors get a contrast halo). `controls::crosshair_position_row` pins monitor identity at edit start; `Store::set_position` coalesces per axis, preserving an untouched sibling axis. |
| `value_entry::value_readout_with` | `Button`, core `Input` | Sized variant of the existing readout; coordinate entries use `COORD_W` × `H_SM`, Outline with a hairline border and `shadow_2xs`. Preview colors are semantic `preview-*` tokens in both themes; preview width is `PREVIEW_W` (the control lane). |
| `value_entry::value_readout(value, min, max, name, edit_label, disabled, busy, busy_label, on_open)` | `Button`, core `Input` | The slider's number as an editable button (see "Value entry"); `on_open` captures the edit's aim and returns its commit; `value_entry::entry_value` holds a typed number to the range. |
| `disclosure::switch_disclosure(row, open, rows)` | `Collapsible` (`reveal`) | A switch row whose child rows exist only while its setting is on; each child draws the card's inset divider. Screen readers hear the switch's checked state; the closed region is hidden and takes no presses. `controls::switch_disclosure(id, rows)` binds a Bool setting; `controls::hdr_disclosure(id, rows)` opens with HDR instead (DisplayHDR's HDR Brightness). |
| `disclosure::disclosure(title, open, on_toggle, content)` | `Collapsible` (`reveal`) | A user-toggled header styled as a group title (`group_title`'s type and inset, no fill at rest, faint hover wash, focus ring; button role, `expanded` state, Space / Return) with a small chevron at the end of the title row, as macOS's disclosure groups. `controls::disclosure(id, title, default_open, content)` keeps the choice in `prefs.collapsed_groups` / `expanded_groups`, so a group may start collapsed. |
| `color_field::color_field(rgb, labels, disabled, on_commit)` | `Popover`, `ColorPicker` (`ColorArea`, `ColorSlider`, `ColorField`, `ColorSwatch`), `Button` | A swatch button with the hex value; the popover is a draft: Done, a press outside or the swatch commit it once, Escape drops it; R / G / B typed as numbers. `controls::color_setting(ids, name)` writes only the changed channels in R, G, B order through `Store::set_settings` (each planned, confirmed and verified alone), deferring while another write runs. |
| `tab_strip::tab_strip(items, selected, label, on_press)` | `Tab`s (outside `Tabs`) in a named tab-list row, in a horizontal `Scroll` | One sliding selection block (`View::follow`) on `selected`, the device's value, moving only once the device reports it; a press (click, Space, Return) calls `on_press`. **Arrow keys, Home and End are disabled on purpose:** NSH's `Tabs` activates the tab the arrows reach, and a press here is a confirmed monitor write, so each enabled tab is its own Tab stop. Scrolls sideways when the tabs do not fit, with a native fade at each edge that hides more; per-tab disabled, status dot and hint (tooltip + accessibility description). |
| `nav::nav_button(id, icon, label, selected, on_press)` | `Button` | An icon-only sidebar destination (the bottom bar), named, tooltip, selected state. |
| `material::title_actions(content)` | — | The title band's trailing slot. |
| `arrange::arranger(id, chosen, sections, labels, actions)` | Core responder views (`TouchClaim::on_pan`), `Scroll`, `each`, `icon_btn_ref` | Two-pane drag editor of an ordered list (see "The arranger"); behavior only, the caller maps its data and applies `insert` / `move_to` / `remove`. Pure `drop_target` decides a drop. |

## Overlays

- Native `AlertDialog` for confirmations (side effects, mode switch, cleaning, Panel Protect
  reminders); Escape is the native Cancel role and never sends a command.
- Safe saved switches with confirmation enabled use `ui::show_choices`: Apply, Apply & don't
  ask again, Cancel. The preference can be re-enabled in Preferences under Confirmations. Other
  switches (non-Safe or unknown effects, import/restore offers, and changed-plan retries) use
  Apply / Cancel only. Empty-effect switches have a title without a setting count.
- The color field's popover shares the popup surface of selects and menus; Escape, a press
  outside or the swatch close it, and the focus goes back to the swatch (`Popover`'s own).
- In-window dialogs (`ui::dialog::form_dialog`: the timer's durations, the profile previews, the
  diagnostic report) are
  centered over a `scrim`, rise 10pt from 0.97, close on Escape / Cancel, and give the focus back
  to the command that opened them.
- The diagnostic report's dialog shows the exact text that Copy and Save… take (`ui::text_box`, a
  read-only field in the fixed-width font, `code_size`). Results of its commands are a line under
  the text, not toasts, which the scrim would cover. In a small window the text gets lower, so the
  buttons stay in view.
- The tray popup's height is fixed before it opens (`quick::panel_height`, per entry as drawn):
  on Windows it opens above the taskbar and must not grow past its anchor. The room below the
  controls holds one banner line.

## Verification

### 2026-11-29 — picture modes and switch confirmation (#10)

- macOS demo screenshot matrix: light / dark × en-US / zh-CN × 960×680 / 760×520.
  Inspected `preferences.png`, `preferences-end.png`, and `modes.png` in all eight SDR
  configurations (`.nsh/out/issue10-sdr/`). Radius, typography, spacing, alignment, color,
  surfaces, component geometry and long-content states pass: the Confirmations card follows
  Language, its label and hint fit at both widths, and the trailing switch shares the row spine.
  No layout corrections were needed.
- The HDR demo matrix also renders in all eight configurations. It is a visual check, not
  proof of mode blocking: the demo has no saved copies, so non-current tabs are already
  disabled as Not saved. HDR blocking is proved by the headless flow
  `the_four_modes_are_switchable_and_offered_in_sdr_but_blocked_in_hdr`, which first saves and
  switches all four copies in SDR, then checks their disabled state after switching to HDR.
  Inspected HDR Modes in dark/EN at 960; the disabled picture rows retain their HDR reasons.
- Headless flows verify the named preference switch's checked state and persistence, native
  3-button action order and Cancel role, zero writes on Cancel/dismissal, safe saved-switch
  opt-out, mandatory 2-button risky/offer/retry prompts, and the unchanged reviewed fingerprint
  path. The shared switch supplies hover/pressed/focus and `FAST` motion; reduced motion and
  native-alert presentation remain delegated to the existing shared/system implementations.
- Hover/pressed animation, live reduced motion, native-alert visuals and VoiceOver speech
  were not separately witnessed for this change (motion/accessibility behavior reviewed in
  code and headless tests). Windows/Linux native screenshots still need their own hosts.
  This change adds no sound, new visual tokens or custom animation.

### 2026-11-27 — OSD layout, macOS real host

Evidence: `research/docs/macos-ui-2026-11-27.md` and `research/captures/ui-2026-11-27/`
(macOS 27.2.1; 8 configurations of light / dark × EN / ZH × 960×680 / 760×520, an HDR set,
and accessibility / keyboard checks on the running app against the debug demo monitor).

Finishing checklist:

- **Radius:** pass. Controls use `radius` (6 / 4 on Windows), cards `radius_lg`, small parts
  `radius_sm`, segment fills `radius_inset`. `rounded_full` only on switches, thumbs and spinners.
- **Typography:** pass. Body / caption / subtitle / display steps come from `tokens`; muted
  text uses `muted-foreground`. Fixed: catalog developer notes ("UI level 1..4 = protocol 0..3")
  no longer reach the UI.
- **Spacing and gaps:** pass. Every value is on the scale; remaining literals are audited
  (`SLIDER_W`, `VALUE_W`, `OPTION_H`, `NUMBER_W`, dialog widths). Fixed: an empty banner stack
  no longer adds a gap at the top of a page.
- **Alignment:** pass. Group titles and footers sit on the row text spine (`S3` inside the
  card); the page title aligns with the cards; values are end-aligned with tabular figures.
  Fixed: hidden Custom-only rows stacked three dividers.
- **Color and surfaces:** pass. Every color is a token; accents are per platform; light and
  dark are balanced; one popup surface; shadows only on floating surfaces.
- **Hover / pressed:** shared in `button::pressable`, `nav`, `segmented`, `icon_choice` and
  the number field's step buttons. Disabled controls show neither. Hover timing was checked
  only in code, not live.
- **`ui` layer:** pass. Pages compose `ui` only (no `nsh_base` controls, colors, radii or font
  sizes). New in `ui`: `form`, `nav`, `icon_choice`, `number_field`, `field`, `menu`, and
  `dialog::form_dialog`; the gallery shows each one. The unused `section` was removed.
- **Motion:** the inventory lines for sidebar slide, page cross-fade, gated rows, Custom
  reveal, dialog entrance and the first-load swap were seen in the running app. Reduced motion
  was checked in code only (the system setting was not changed).
- **Accessibility and keyboard (blocking):** pass on macOS through the accessibility tree:
  roles, names and states; `⌘1`…`⌘9`; Tab into the page; Escape; focus returns after dialogs.
  VoiceOver speech, Narrator and Orca were not run.
- **Platforms:** macOS witnessed. Windows (hidden title bar + Mica, Acrylic tray, Fluent
  metrics) and Linux (tray-less launch policy) are implemented and render headless on their
  tokens (`every_page_renders_on_each_desktop`), but are **not witnessed** on real hosts.
- **States of content:** not connected (empty + Retry), first load, HDR, cleaning, gated,
  read-only, reminders due: designed; HDR and gated states seen live on the demo monitor.

Design review:

1. **Task:** the sidebar reads like the monitor's own menu, and Overview answers "what does
   the panel need now?" first.
2. **Actions:** every switch or select writes through the same planner and confirmation path.
   Read-only items say where to change them.
3. **Hierarchy:** one accent (selection and on-states); banners only for PIP/PBP in HDR, cleaning
   and reminders.
4. **Restraint:** "Modes & import" became part of Modes (round 2: profiles' commands moved to the
   title bar); OLED Care has its own page again, and Overview keeps to facts and the controls the user picked (#126, #127);
   the only user-collapsed group is six-axis color (rarely changed); other children follow their
   switch.
5. **Structure:** see Alignment.
6. **Component system:** each control wraps its `nsh_base` element.
7. **Constraints:** 760×520 in EN and ZH, HDR and disconnected states checked; larger text
   and right-to-left were not checked.
8. **Motion:** tokens only.
9. **Real platforms:** macOS only (see above).

2026-11-28 corrections from the operator: SLMB is the catalog's `mprt` (moved to Gaming Features,
labelled SLMB); mode 8 (`srgb`, legacy `hdr` alias) is labelled sRGB after a read-only check; HDR brightness only
shows with HDR (under DisplayHDR on Gaming Features), so in SDR only DisplayHDR is off for HDR's sake.

### 2026-11-17 — first native-look pass (old layout)

Light / dark macOS screenshots; sidebar vibrancy, traffic-light clearance and the slider's
separate `indicator` / `range` parts were fixed then.
