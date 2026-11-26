//! Monitor settings: every catalogued setting, grouped in collapsible sections, children
//! indented under their parent switch and shown only while it enables them.

use super::title;
use crate::controls::setting_row;
use crate::i18n::{self, group_label, group_order, t, Key};
use crate::store::store;
use crate::ui::{self, BannerVariant};
use moncontrol_protocol::model::ModelId;
use nsh_core::prelude::*;

/// Parent → children, applied only to ids the model has.
pub const CHILDREN: &[(&str, &[&str])] = &[
    ("static_screen_detection", &["static_screen_start", "static_screen_required", "static_screen_level"]),
    ("multi_logo_detection", &["multi_logo_level"]),
    ("taskbar_detection", &["taskbar_level"]),
    ("boundary_detection", &["boundary_level"]),
    ("v_split_detection", &["v_split_level"]),
    ("multi_icon_detection", &["multi_icon_level"]),
    ("auto_dim", &["auto_dim_start", "auto_dim_reduce", "auto_dim_level"]),
    (
        "crosshair",
        &["crosshair_icon", "crosshair_color_mode", "crosshair_size", "crosshair_r", "crosshair_g", "crosshair_b", "crosshair_x", "crosshair_y"],
    ),
    ("alarm_clock", &[
        "alarm_clock_preset",
        "alarm_clock_min_1",
        "alarm_clock_sec_1",
        "alarm_clock_min_2",
        "alarm_clock_sec_2",
        "alarm_clock_min_3",
        "alarm_clock_sec_3",
        "alarm_clock_min_4",
        "alarm_clock_sec_4",
        "alarm_clock_position",
        "alarm_clock_x",
        "alarm_clock_y",
    ]),
    ("refresh_rate_overlay", &["refresh_rate_position", "refresh_rate_x", "refresh_rate_y"]),
    ("optix_scope", &["optix_scope_ratio"]),
    ("pip", &["pip_size", "pip_ratio", "pip_position", "pip_x", "pip_y"]),
    ("ai_brightness", &["ai_brightness_custom"]),
    ("rgb_led", &["rgb_brightness"]),
    ("color_temperature", &["color_r", "color_g", "color_b"]),
];

const SIX_AXIS_PREFIX: &str = "six_axis_";

fn parent_of(id: &str) -> Option<&'static str> {
    CHILDREN.iter().find(|(_, kids)| kids.contains(&id)).map(|(p, _)| *p)
}

/// Whether child `id` of `parent` is shown for the current values.
fn child_visible(parent: &str, id: &str) -> bool {
    let s = store();
    let on = match parent {
        "color_temperature" => s.value(parent) == Some(5),
        "ai_brightness" => s.value(parent) == Some(2),
        _ => s.value(parent) == Some(1),
    };
    on && match id {
        "crosshair_r" | "crosshair_g" | "crosshair_b" => s.value("crosshair_color_mode") == Some(1),
        "alarm_clock_min_1" | "alarm_clock_sec_1" => s.value("alarm_clock_preset") == Some(1),
        "alarm_clock_min_2" | "alarm_clock_sec_2" => s.value("alarm_clock_preset") == Some(2),
        "alarm_clock_min_3" | "alarm_clock_sec_3" => s.value("alarm_clock_preset") == Some(3),
        "alarm_clock_min_4" | "alarm_clock_sec_4" => s.value("alarm_clock_preset") == Some(4),
        "alarm_clock_x" | "alarm_clock_y" => s.value("alarm_clock_position") == Some(4),
        "refresh_rate_x" | "refresh_rate_y" => s.value("refresh_rate_position") == Some(4),
        "pip_x" | "pip_y" => s.value("pip_position") == Some(4),
        _ => true,
    }
}

fn collapsed(key: &str) -> bool {
    store().prefs().collapsed_groups.iter().any(|g| g == key)
}

fn toggle_group(key: &'static str) {
    store().update_prefs(|p| {
        if let Some(i) = p.collapsed_groups.iter().position(|g| g == key) {
            p.collapsed_groups.remove(i);
        } else {
            p.collapsed_groups.push(key.to_string());
        }
    });
}

/// A setting row plus its children (indented, revealed while the parent enables them).
fn setting_tree(model: ModelId, id: &'static str) -> Option<View> {
    let row = setting_row(id, 0, None, true)?;
    let kids: Vec<&'static str> = CHILDREN
        .iter()
        .find(|(p, _)| *p == id)
        .map(|(_, k)| k.iter().copied().filter(|k| model.catalog().iter().any(|x| x.id == *k)).collect())
        .unwrap_or_default();
    Some(view().child(row).children(kids.into_iter().map(move |k| {
        when(move || child_visible(id, k), move || {
            ui::motion::glide();
            let enter = motion().entering(ui::motion::fade_in(ui::motion::FAST));
            setting_row(k, 1, None, true).map(|r| r.bind_motion(&enter))
        })
    })))
}

fn group_section(model: ModelId, group: &'static str) -> AnyElement {
    let top: Vec<&'static str> = model
        .catalog()
        .iter()
        .filter(|x| x.group == group && parent_of(x.id).is_none() && !x.id.starts_with(SIX_AXIS_PREFIX))
        .map(|x| x.id)
        .collect();
    let six: Vec<&'static str> = model.catalog().iter().filter(|x| x.group == group && x.id.starts_with(SIX_AXIS_PREFIX)).map(|x| x.id).collect();
    let content = view()
        .children(top.into_iter().filter_map(move |id| setting_tree(model, id)))
        .child((!six.is_empty()).then(move || {
            view().pl(px(ui::tokens::S2)).child(ui::section(
                || t(Key::SixAxis).into(),
                || !collapsed("six_axis"),
                || toggle_group("six_axis"),
                view().children(six.into_iter().filter_map(|id| setting_row(id, 1, None, true))),
            ))
        }));
    ui::section(move || group_label(group, i18n::current()).into(), move || !collapsed(group), move || toggle_group(group), content).into_element()
}

pub fn page() -> impl IntoElement {
    let s = store();
    view()
        .gap(px(ui::tokens::S2))
        .child(title(Key::MonitorSettings))
        .child(when(move || s.hdr(), || ui::banner(BannerVariant::Warning, || t(Key::HdrBanner).into(), None)))
        .child(dynamic(move || {
            let model = s.model();
            untracked(|| {
                let Some(model) = model else {
                    return ui::empty(ui::IconName::Monitor, || t(Key::NotFound).into(), None, None).into_element();
                };
                let mut groups: Vec<&'static str> = group_order().filter(|g| model.catalog().iter().any(|x| x.group == *g)).collect();
                for x in model.catalog() {
                    if !groups.contains(&x.group) {
                        groups.push(x.group);
                    }
                }
                view().children(groups.into_iter().map(move |g| group_section(model, g))).into_element()
            })
        }))
}
