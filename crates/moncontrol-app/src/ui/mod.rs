//! The app's styled component layer. Features compose these; they never import controls from
//! `nsh_base` or write colors, radii, paddings or font sizes.

pub mod arrange;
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
pub mod text_box;
pub mod toast;
pub mod tokens;
pub mod tooltip;
pub mod value_entry;

pub use arrange::{ArrangeActions, ArrangeItem, ArrangeKind, ArrangeLabels, ArrangeSection, ArrangeSource, arranger};
pub use busy::{busy_overlay, spinner_slot};
pub use button::{Size, Variant, btn, btn_with};
pub use color_field::{ColorLabels, color_field};
pub use dialog::{ChoiceDialog, Confirm, ask, show_choices};
pub use disclosure::{disclosure, switch_disclosure};
pub use field::field;
pub use form::{
    FormItem, TextFn, divided, fact, facts, form_card, form_group, form_page, group_footer, group_title, txt,
};
pub use icon::{IconName, IconSize, icon};
pub use icon_button::{icon_btn, icon_btn_ref};
pub use icon_choice::{IconOption, icon_choice};
pub use layout::{
    BadgeVariant, BannerVariant, badge, banner, empty, row, row_with_error, separator, skeleton, spinner, surface,
};
pub use menu::{MenuEntry, more_menu};
pub use nav::{NavEntry, nav, nav_button};
pub use number_field::number_field;
pub use segmented::{SegOption, segmented};
pub use select::{Choice, choice_select};
pub use slider::value_slider;
pub use switch::{toggle_switch, toggle_switch_with};
pub use tab_strip::{TabItem, tab_strip};
pub mod position_picker;
pub use text_box::text_box;
pub use toast::{Host as ToastHost, Tone, show as toast, show_besides_row as toast_besides_row, toast_host};
pub use value_entry::{entry_value, value_readout, value_readout_with};
