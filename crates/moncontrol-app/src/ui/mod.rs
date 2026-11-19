//! The app's styled component layer. Features compose these; they never import controls from
//! `nsh_base` or write colors, radii, paddings or font sizes.

pub mod button;
pub mod checkbox;
pub mod dialog;
pub mod heatmap;
pub mod icon;
pub mod icon_button;
pub mod layout;
pub mod material;
pub mod motion;
pub mod segmented;
pub mod select;
pub mod slider;
pub mod switch;
pub mod toast;
pub mod tokens;
pub mod tooltip;

pub use button::{btn, btn_with, Size, Variant};
pub use dialog::{ask, Confirm};
pub use heatmap::heatmap;
pub use icon::{icon, IconName, IconSize};
pub use icon_button::icon_btn;
pub use layout::{badge, banner, empty, row, section, separator, skeleton, spinner, surface, BadgeVariant, BannerVariant};
pub use segmented::{segmented, SegOption};
pub use select::{choice_select, Choice};
pub use slider::value_slider;
pub use switch::toggle_switch;
pub use toast::{show as toast, toast_host, Tone};
