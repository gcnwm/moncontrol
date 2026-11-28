//! The app's styled component layer. Features compose these; they never import controls from
//! `nsh_base` or write colors, radii, paddings or font sizes.

pub mod busy;
pub mod button;
pub mod checkbox;
pub mod color_field;
pub mod dialog;
pub mod disclosure;
pub mod field;
pub mod form;
pub mod icon;
pub mod icon_button;
pub mod icon_choice;
pub mod layout;
pub mod material;
pub mod menu;
pub mod motion;
pub mod nav;
pub mod number_field;
pub mod segmented;
pub mod select;
pub mod slider;
pub mod switch;
pub mod tab_strip;
pub mod toast;
pub mod tokens;
pub mod tooltip;

pub use busy::{busy_overlay, spinner_slot, value_readout};
pub use button::{btn, btn_with, Size, Variant};
pub use color_field::{color_field, ColorLabels};
pub use dialog::{ask, show_choices, ChoiceDialog, Confirm};
pub use disclosure::{disclosure, switch_disclosure};
pub use field::field;
pub use form::{divided, form_card, form_group, form_page, group_footer, group_title, txt, FormItem, TextFn};
pub use icon::{icon, IconName, IconSize};
pub use icon_button::icon_btn;
pub use icon_choice::{icon_choice, IconOption};
pub use menu::{more_menu, MenuEntry};
pub use nav::{nav, nav_button, NavEntry};
pub use number_field::number_field;
pub use layout::{badge, banner, empty, row, row_with_error, separator, skeleton, spinner, surface, BadgeVariant, BannerVariant};
pub use segmented::{segmented, SegOption};
pub use select::{choice_select, Choice};
pub use slider::value_slider;
pub use switch::{toggle_switch, toggle_switch_with};
pub use tab_strip::{tab_strip, TabItem};
pub use toast::{show as toast, show_besides_row as toast_besides_row, toast_host, Host as ToastHost, Tone};
