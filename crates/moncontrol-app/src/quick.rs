//! The tray panel's list (`prefs.quick_controls`): setting ids and the structural tokens
//! `@group:<n>`, `@separator:<n>` and `@spacer:<n>`, `<n>` the smallest unused positive integer of
//! its kind, so every entry is a unique key. Ids the connected model lacks (another monitor's
//! settings) and unknown `@…` tokens (a later version's) are not shown but keep their place: the
//! edits below take display indices (of the entries shown) and map them back to the stored list.
//! Older versions skip every id outside the catalog, so the list stays readable after a downgrade.
//! Pure logic: no UI, no store.

use crate::osd::{self, Category};
use crate::ui::IconName;

/// One entry of the list. Structural entries carry their whole token (their key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickItem<'a> {
    Setting(&'a str),
    Group(&'a str),
    Separator(&'a str),
    Spacer(&'a str),
    /// A token of a kind this version doesn't know (or a malformed one).
    Unknown,
}

/// A kind of structural entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Structure {
    Group,
    Separator,
    Spacer,
}

impl Structure {
    fn name(self) -> &'static str {
        match self {
            Structure::Group => "group",
            Structure::Separator => "separator",
            Structure::Spacer => "spacer",
        }
    }
}

pub fn parse(token: &str) -> QuickItem<'_> {
    let Some(rest) = token.strip_prefix('@') else {
        return QuickItem::Setting(token);
    };
    let Some((kind, n)) = rest.split_once(':') else {
        return QuickItem::Unknown;
    };
    // Only the canonical number (no sign, no leading zero) names an entry, so keys stay unique.
    if n.parse::<u32>()
        .ok()
        .filter(|v| *v > 0 && v.to_string() == n)
        .is_none()
    {
        return QuickItem::Unknown;
    }
    match kind {
        "group" => QuickItem::Group(token),
        "separator" => QuickItem::Separator(token),
        "spacer" => QuickItem::Spacer(token),
        _ => QuickItem::Unknown,
    }
}

/// A new token of `kind`: the smallest positive number `list` doesn't use for it.
pub fn new_token(kind: Structure, list: &[String]) -> String {
    (1..)
        .map(|n| format!("@{}:{n}", kind.name()))
        .find(|t| !list.contains(t))
        .expect("a free number")
}

/// Whether an entry is shown: a setting the connected model has, or a known structural token.
fn shown(token: &str, has: &impl Fn(&str) -> bool) -> bool {
    match parse(token) {
        QuickItem::Setting(id) => has(id),
        QuickItem::Unknown => false,
        _ => true,
    }
}

/// The stored index of the shown entry `display`, if there is one.
pub fn storage_index(list: &[String], display: usize, has: impl Fn(&str) -> bool) -> Option<usize> {
    list.iter()
        .enumerate()
        .filter(|(_, t)| shown(t, &has))
        .nth(display)
        .map(|(i, _)| i)
}

/// Puts `token` before the shown entry `display` (after any hidden entries before it), or at the
/// end when `display` is past the last one.
pub fn insert(list: &mut Vec<String>, token: String, display: usize, has: impl Fn(&str) -> bool) {
    let at = storage_index(list, display, &has).unwrap_or(list.len());
    list.insert(at, token);
}

/// Moves the shown entry `from` so that it ends up the shown entry `to`. Only that entry moves
/// (a group header moves alone; the entries under it join the group above). Moving down it goes
/// right after the shown entry `to`, moving up right before it, so hidden entries next to the
/// destination stay on their side of it (past the last shown entry: the end of the list).
pub fn move_to(list: &mut Vec<String>, from: usize, to: usize, has: impl Fn(&str) -> bool) {
    if from == to {
        return;
    }
    let Some(at) = storage_index(list, from, &has) else {
        return;
    };
    let dest = storage_index(list, to, &has);
    let token = list.remove(at);
    // Down, the destination moved up by one with the removal, so just after it is `dest`; up,
    // the destination is before `at` and unmoved, so just before it is `dest` too.
    match dest {
        Some(dest) => list.insert(dest, token),
        None => list.push(token),
    }
}

/// Removes the shown entry `display`; returns its token when it was a group (its collapse state
/// is the caller's to forget).
pub fn remove(
    list: &mut Vec<String>,
    display: usize,
    has: impl Fn(&str) -> bool,
) -> Option<String> {
    let at = storage_index(list, display, &has)?;
    let token = list.remove(at);
    matches!(parse(&token), QuickItem::Group(_)).then_some(token)
}

/// The title of the group at stored index `group`: the OSD menu of the first setting below it
/// that the model has, up to the next group. `None` when the group has none (a generic title).
pub fn group_title(list: &[String], group: usize, has: impl Fn(&str) -> bool) -> Option<Category> {
    for token in list.iter().skip(group + 1) {
        match parse(token) {
            QuickItem::Group(_) => return None,
            QuickItem::Setting(id) if has(id) => return osd::category_of(id),
            _ => {}
        }
    }
    None
}

/// What the tray panel draws.
#[derive(Debug, Clone, PartialEq)]
pub enum TrayItem {
    Setting(String),
    /// A header the user collapses; `items` are the entries it governs (built either way, so a
    /// collapse does not rebuild them), `open` whether they show.
    Group {
        token: String,
        title: Option<Category>,
        open: bool,
        items: Vec<TrayItem>,
    },
    Separator(String),
    Spacer(String),
}

/// The tray's entries: hidden ones left out; a group with no setting the model has left out with
/// everything under it; separators and spaces at the start or end of the list or of a group left
/// out, and a run of separators drawn as one.
pub fn tray_layout(
    list: &[String],
    has: impl Fn(&str) -> bool,
    open: impl Fn(&str) -> bool,
) -> Vec<TrayItem> {
    let mut top = Vec::new();
    let mut groups: Vec<(String, usize, Vec<TrayItem>)> = Vec::new();
    for (i, token) in list.iter().enumerate() {
        let item = match parse(token) {
            QuickItem::Setting(id) if has(id) => TrayItem::Setting(id.to_string()),
            QuickItem::Group(t) => {
                groups.push((t.to_string(), i, Vec::new()));
                continue;
            }
            QuickItem::Separator(t) => TrayItem::Separator(t.to_string()),
            QuickItem::Spacer(t) => TrayItem::Spacer(t.to_string()),
            _ => continue,
        };
        match groups.last_mut() {
            Some((_, _, items)) => items.push(item),
            None => top.push(item),
        }
    }
    // The top level is tidied as a whole once its groups are in: a separator before a drawn
    // group header stays, one before a group left out becomes trailing and goes.
    let mut out = top;
    for (token, at, items) in groups {
        if !items.iter().any(|i| matches!(i, TrayItem::Setting(_))) {
            continue;
        }
        let title = group_title(list, at, &has);
        let open = open(&token);
        out.push(TrayItem::Group {
            token,
            title,
            open,
            items: tidy(items),
        });
    }
    tidy(out)
}

/// Drops separators and spaces at either end and merges a run of separators.
fn tidy(items: Vec<TrayItem>) -> Vec<TrayItem> {
    let structural = |i: &TrayItem| matches!(i, TrayItem::Separator(_) | TrayItem::Spacer(_));
    let mut out: Vec<TrayItem> = Vec::new();
    for item in items {
        if matches!(item, TrayItem::Separator(_))
            && matches!(out.last(), Some(TrayItem::Separator(_)))
        {
            continue;
        }
        if structural(&item) && out.is_empty() {
            continue;
        }
        out.push(item);
    }
    while out.last().is_some_and(structural) {
        out.pop();
    }
    out
}

/// Height of the tray popup for `items`: its header, each entry, and room for one banner line
/// (reminder, cleaning, error or HDR). Fixed before the popup opens, because on Windows it opens
/// above the taskbar and must not grow past its anchor afterwards.
pub fn panel_height(items: &[TrayItem]) -> f32 {
    fn sum(items: &[TrayItem]) -> f32 {
        items
            .iter()
            .map(|i| match i {
                TrayItem::Setting(_) => 44.0,
                TrayItem::Group { open, items, .. } => 32.0 + if *open { sum(items) } else { 0.0 },
                TrayItem::Separator(_) => 17.0,
                TrayItem::Spacer(_) => 24.0,
            })
            .sum()
    }
    (124.0 + sum(items)).clamp(200.0, 560.0)
}

/// Brightness gets its sun; every other setting the icon of its OSD page.
pub fn icon_for(id: &str) -> IconName {
    use crate::osd::Category::*;
    if id == "brightness" {
        return IconName::Sun;
    }
    match osd::category_of(id) {
        Some(AiNavigator) => IconName::Sparkle,
        Some(Gaming) => IconName::Gamepad,
        Some(Modes) => IconName::Image,
        Some(Input) => IconName::Input,
        Some(Pip) => IconName::Pip,
        Some(OledCare) => IconName::Shield,
        _ => IconName::Sliders,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    /// The connected model: everything but `other_model_id`.
    fn has(id: &str) -> bool {
        id != "other_model_id"
    }

    #[test]
    fn tokens_parse_and_settings_pass_through() {
        assert_eq!(parse("brightness"), QuickItem::Setting("brightness"));
        assert_eq!(parse("@group:1"), QuickItem::Group("@group:1"));
        assert_eq!(
            parse("@separator:12"),
            QuickItem::Separator("@separator:12")
        );
        assert_eq!(parse("@spacer:3"), QuickItem::Spacer("@spacer:3"));
        for unknown in [
            "@foo:1",
            "@group",
            "@group:0",
            "@group:01",
            "@group:x",
            "@group:-1",
        ] {
            assert_eq!(parse(unknown), QuickItem::Unknown, "{unknown}");
        }
    }

    #[test]
    fn new_tokens_take_the_smallest_unused_number_of_their_kind() {
        let l = list(&["@group:1", "@group:3", "@separator:1", "brightness"]);
        assert_eq!(new_token(Structure::Group, &l), "@group:2");
        assert_eq!(new_token(Structure::Separator, &l), "@separator:2");
        assert_eq!(new_token(Structure::Spacer, &l), "@spacer:1");
    }

    #[test]
    fn edits_map_display_indices_and_keep_hidden_entries_in_place() {
        // Shown: brightness(0) @group:1(1) contrast(2) @separator:1(3).
        let base = list(&[
            "other_model_id",
            "brightness",
            "@later:1",
            "@group:1",
            "contrast",
            "other_model_id",
            "@separator:1",
        ]);
        assert_eq!(storage_index(&base, 0, has), Some(1));
        assert_eq!(storage_index(&base, 2, has), Some(4));
        assert_eq!(storage_index(&base, 4, has), None);

        let mut l = base.clone();
        insert(&mut l, "gamma".into(), 2, has);
        assert_eq!(
            l,
            list(&[
                "other_model_id",
                "brightness",
                "@later:1",
                "@group:1",
                "gamma",
                "contrast",
                "other_model_id",
                "@separator:1"
            ])
        );
        let mut l = base.clone();
        insert(&mut l, "gamma".into(), 9, has);
        assert_eq!(
            l.last().map(String::as_str),
            Some("gamma"),
            "past the end appends"
        );

        let mut l = base.clone();
        move_to(&mut l, 0, 2, has);
        assert_eq!(
            l,
            list(&[
                "other_model_id",
                "@later:1",
                "@group:1",
                "contrast",
                "brightness",
                "other_model_id",
                "@separator:1"
            ])
        );
        let mut l = base.clone();
        move_to(&mut l, 3, 0, has);
        assert_eq!(
            l,
            list(&[
                "other_model_id",
                "@separator:1",
                "brightness",
                "@later:1",
                "@group:1",
                "contrast",
                "other_model_id"
            ])
        );

        let mut l = base.clone();
        assert_eq!(
            remove(&mut l, 1, has),
            Some("@group:1".into()),
            "a removed group returns its token"
        );
        assert_eq!(
            l,
            list(&[
                "other_model_id",
                "brightness",
                "@later:1",
                "contrast",
                "other_model_id",
                "@separator:1"
            ])
        );
        assert_eq!(remove(&mut l, 0, has), None);
        assert_eq!(
            l,
            list(&[
                "other_model_id",
                "@later:1",
                "contrast",
                "other_model_id",
                "@separator:1"
            ])
        );
    }

    #[test]
    fn a_downward_move_leaves_hidden_entries_after_the_destination_where_they_are() {
        let mut l = list(&["@group:1", "brightness", "other_model_id", "contrast"]);
        move_to(&mut l, 0, 1, has);
        assert_eq!(
            l,
            list(&["brightness", "@group:1", "other_model_id", "contrast"]),
            "the hidden entry stays in the group"
        );
        let mut l = list(&["brightness", "contrast", "other_model_id"]);
        move_to(&mut l, 0, 1, has);
        assert_eq!(l, list(&["contrast", "brightness", "other_model_id"]));
        // Up: right before the destination, after the hidden entries before it.
        let mut l = list(&["other_model_id", "brightness", "contrast"]);
        move_to(&mut l, 1, 0, has);
        assert_eq!(l, list(&["other_model_id", "contrast", "brightness"]));
    }

    #[test]
    fn group_titles_follow_the_first_setting_below() {
        let mut l = list(&[
            "@group:1",
            "@separator:1",
            "@spacer:1",
            "other_model_id",
            "brightness",
            "audio_volume",
            "@group:2",
            "pixel_shift",
            "@group:3",
            "@separator:2",
        ]);
        assert_eq!(
            group_title(&l, 0, has),
            Some(Category::Modes),
            "first setting, skipping structure and missing ids"
        );
        assert_eq!(group_title(&l, 6, has), Some(Category::OledCare));
        assert_eq!(group_title(&l, 8, has), None, "no setting below");
        assert_eq!(
            group_title(&list(&["@group:1", "@group:2", "brightness"]), 0, has),
            None,
            "stops at the next group"
        );
        // Reordering changes the title.
        move_to(&mut l, 4, 1, has);
        assert_eq!(group_title(&l, 0, has), Some(Category::General));
    }

    #[test]
    fn tray_layout_hides_collapsed_and_empty_groups_and_tidies_structure() {
        let l = list(&[
            "@separator:1",
            "@spacer:1",
            "brightness",
            "@separator:2",
            "@separator:3",
            "other_model_id",
            "@separator:4",
            "contrast",
            "@spacer:2",
            "@group:1",
            "@separator:5",
            "pixel_shift",
            "@spacer:3",
            "@group:2",
            "@separator:6",
            "other_model_id",
            "@group:3",
            "audio_volume",
            "@separator:7",
        ]);
        let items = tray_layout(&l, has, |t| t != "@group:3");
        assert_eq!(
            items,
            vec![
                TrayItem::Setting("brightness".into()),
                TrayItem::Separator("@separator:2".into()),
                TrayItem::Setting("contrast".into()),
                TrayItem::Spacer("@spacer:2".into()),
                TrayItem::Group {
                    token: "@group:1".into(),
                    title: Some(Category::OledCare),
                    open: true,
                    items: vec![TrayItem::Setting("pixel_shift".into())]
                },
                TrayItem::Group {
                    token: "@group:3".into(),
                    title: Some(Category::General),
                    open: false,
                    items: vec![TrayItem::Setting("audio_volume".into())]
                },
            ]
        );
    }

    #[test]
    fn structure_before_a_drawn_group_stays_and_before_a_hidden_one_goes() {
        let l = list(&["brightness", "@separator:1", "@group:1", "pixel_shift"]);
        let items = tray_layout(&l, has, |_| true);
        assert_eq!(items.len(), 3);
        assert_eq!(items[1], TrayItem::Separator("@separator:1".into()));
        assert_eq!(panel_height(&items), 124.0 + 44.0 + 17.0 + 32.0 + 44.0);
        let l = list(&["brightness", "@spacer:1", "@group:1", "other_model_id"]);
        assert_eq!(
            tray_layout(&l, has, |_| true),
            vec![TrayItem::Setting("brightness".into())],
            "the group is left out, its space trails"
        );
    }

    #[test]
    fn panel_height_counts_each_kind_and_clamps() {
        let s = |id: &str| TrayItem::Setting(id.into());
        assert_eq!(panel_height(&[]), 200.0);
        assert_eq!(
            panel_height(&[s("a"), s("b"), s("c"), s("d"), s("e")]),
            344.0,
            "the default five controls"
        );
        let group = |open| TrayItem::Group {
            token: "@group:1".into(),
            title: None,
            open,
            items: vec![s("b"), TrayItem::Spacer("@spacer:1".into())],
        };
        assert_eq!(
            panel_height(&[
                s("a"),
                TrayItem::Separator("@separator:1".into()),
                group(true)
            ]),
            124.0 + 44.0 + 17.0 + 32.0 + 44.0 + 24.0
        );
        assert_eq!(
            panel_height(&[s("a"), s("x"), group(false)]),
            124.0 + 88.0 + 32.0,
            "a collapsed group counts its header only"
        );
        assert_eq!(
            panel_height(&(0..20).map(|_| s("a")).collect::<Vec<_>>()),
            560.0
        );
    }
}
