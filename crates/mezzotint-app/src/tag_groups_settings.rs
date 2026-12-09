//! Settings › Tag groups (ADR 0017): a row per group (its name, one of the seven colours, its tags through the tag
//! editor), **Add group** and remove per row. Each change is one `Edit::TagGroups` with the whole list, so it undoes.
//! A grouped tag's chip takes its group's colour everywhere, and chips sort by group, then name: the groups are a
//! GPUI global (`TagColours`) the chips read, set whenever the list is read or changed.

use crate::app::MezzotintApp;
use crate::chrome::{boxed_list, list_row, meta, section_title_help};
use crate::look;
use crate::showme::anchor;
use crate::tag_editor::{TagTarget, chip};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, Global, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, rems,
};
use mezzotint_core::labels::{Colour, MAX_GROUPS, TagGroup};
use mezzotint_core::query::COLOURS;
use mezzotint_core::smart::new_id;
use std::collections::HashMap;

/// Each grouped tag's group (its place in the list, for sorting) and colour.
#[derive(Default)]
pub struct TagColours(HashMap<String, (usize, Colour)>);

impl Global for TagColours {}

/// The chips' colours from `groups` (none: no library, so none coloured); every window draws again.
pub fn publish(groups: Option<&[TagGroup]>, cx: &mut App) {
    let map = groups
        .into_iter()
        .flatten()
        .enumerate()
        .flat_map(|(i, g)| g.tags.iter().map(move |t| (t.clone(), (i, g.colour))))
        .collect();
    cx.set_global(TagColours(map));
    cx.refresh_windows();
}

fn group_of(tag: &str, cx: &App) -> Option<(usize, Colour)> {
    cx.try_global::<TagColours>()?.0.get(tag).copied()
}

/// A grouped tag's chip colour (its group's, from `look.rs`'s label constants), or none.
#[must_use]
pub fn chip_colour(tag: &str, cx: &App) -> Option<Hsla> {
    let (_, c) = group_of(tag, cx)?;
    Some(look::mark(look::label_pair(c), cx.theme().is_dark()))
}

/// `tags` in chip order: grouped ones first, by their group's place, then the rest; each by name.
#[must_use]
pub fn sorted<'a>(tags: impl IntoIterator<Item = &'a String>, cx: &App) -> Vec<&'a String> {
    let mut out: Vec<&String> = tags.into_iter().collect();
    out.sort_by_cached_key(|t| (group_of(t, cx).map_or(usize::MAX, |(i, _)| i), (*t).clone()));
    out
}

/// `list` with a new group at the end, named "New group" (none past `MAX_GROUPS`).
#[must_use]
pub fn with_new(list: &[TagGroup]) -> Option<Vec<TagGroup>> {
    if list.len() >= MAX_GROUPS {
        return None;
    }
    let taken: Vec<&str> = list.iter().map(|g| g.id.as_str()).collect();
    let mut out = list.to_vec();
    out.push(TagGroup {
        id: new_id(&taken),
        name: "New group".into(),
        colour: Colour::Blue,
        tags: Vec::new(),
    });
    Some(out)
}

/// `list` with group `id` changed by `change`; none when nothing changes.
#[must_use]
pub fn with_changed(list: &[TagGroup], id: &str, change: impl FnOnce(&mut TagGroup)) -> Option<Vec<TagGroup>> {
    let mut out = list.to_vec();
    let g = out.iter_mut().find(|g| g.id == id)?;
    let before = g.clone();
    change(g);
    (*g != before).then_some(out)
}

/// `list` without group `id`; none when it isn't there.
#[must_use]
pub fn without(list: &[TagGroup], id: &str) -> Option<Vec<TagGroup>> {
    let out: Vec<TagGroup> = list.iter().filter(|g| g.id != id).cloned().collect();
    (out.len() != list.len()).then_some(out)
}

/// `list` with group `at`'s tags `tags`: a tag another group had moves here (a tag is in one group only).
#[must_use]
pub fn with_tags(list: &[TagGroup], at: usize, tags: &[String]) -> Vec<TagGroup> {
    let mut out = list.to_vec();
    for (i, g) in out.iter_mut().enumerate() {
        if i == at {
            g.tags = tags.to_vec();
        } else {
            g.tags.retain(|t| !tags.contains(t));
        }
    }
    out
}

fn swatches(i: usize, g: &TagGroup, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let theme = cx.theme().clone();
    let dark = theme.is_dark();
    let dots = COLOURS.iter().map(|&(name, colour)| {
        let chosen = g.colour == colour;
        let id = g.id.clone();
        div()
            .id(SharedString::from(format!("tag-group-{i}-colour-{name}")))
            .size(rems(1.25))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .border_2()
            .border_color(if chosen {
                theme.foreground
            } else {
                gpui_kit::transparent_black()
            })
            .hover(|s| s.border_color(theme.muted_foreground))
            .child(
                div()
                    .size(rems(0.75))
                    .rounded_full()
                    .bg(look::mark(look::label_pair(colour), dark)),
            )
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(name).build(window, cx))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.change_tag_group(&id, "Changed the group's colour", |g| g.colour = colour, cx);
            }))
            .test_support()
    });
    div().flex().items_center().children(dots).into_any_element()
}

fn group_row(app: &MezzotintApp, i: usize, g: &TagGroup, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let list = app.tag_groups.as_deref().unwrap_or_default();
    let naming = app
        .tag_group_naming
        .as_ref()
        .filter(|(id, _, _)| *id == g.id)
        .map(|(_, input, _)| input.clone());
    let name = if let Some(input) = naming {
        div()
            .id(SharedString::from(format!("tag-group-{i}-name")))
            .w(rems(12.))
            // the field passes its Esc on: it ends the naming, nothing changed
            .on_action(cx.listener(|app, _: &gpui_kit::component::input::Escape, _, cx| {
                app.finish_tag_group_name(false, cx);
            }))
            .child(Input::new(&input).small())
            .test_support()
            .into_any_element()
    } else {
        let id = g.id.clone();
        Button::new(SharedString::from(format!("tag-group-{i}-name")))
            .label(g.name.clone())
            .ghost()
            .small()
            .tooltip("Rename")
            .on_click(cx.listener(move |app, _, window, cx| app.start_tag_group_name(&id, window, cx)))
            .into_any_element()
    };
    let chips = sorted(&g.tags, cx)
        .into_iter()
        .enumerate()
        .map(|(j, t)| chip(SharedString::from(format!("tag-group-{i}-tag-{j}")), t.clone(), cx).test_support())
        .collect::<Vec<_>>();
    let (groups, remove_id) = (list.to_vec(), g.id.clone());
    let edit = Button::new(SharedString::from(format!("tag-group-{i}-tags")))
        .icon(IconName::Tag)
        .label("Tags")
        .ghost()
        .small()
        .on_click(cx.listener(move |app, _, window, cx| {
            app.open_tags(
                TagTarget::Group {
                    groups: groups.clone(),
                    at: i,
                },
                window,
                cx,
            );
        }));
    let remove = Button::new(SharedString::from(format!("tag-group-{i}-remove")))
        .icon(IconName::Trash)
        .accessibility_label("Remove this group")
        .tooltip("Remove this group")
        .ghost()
        .small()
        .on_click(cx.listener(move |app, _, _, cx| {
            if let Some(next) = app.tag_groups.as_deref().and_then(|l| without(l, &remove_id)) {
                app.change_tag_groups("Removed the tag group".into(), next, cx);
            }
        }));
    list_row(SharedString::from(format!("tag-group-{i}")), cx)
        .flex_wrap()
        .gap_2()
        .child(name)
        .child(swatches(i, g, cx))
        .child(div().flex_1().min_w_0().flex().flex_wrap().gap_1().children(chips))
        .child(edit)
        .child(remove)
        .into_any_element()
}

/// Settings' Tag groups section: only with a library open and the groups read.
pub fn section(app: &MezzotintApp, _window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    app.library.as_ref()?;
    let list = app.tag_groups.clone()?;
    let mut rows: Vec<AnyElement> = list.iter().enumerate().map(|(i, g)| group_row(app, i, g, cx)).collect();
    if rows.is_empty() {
        let words = "No groups yet. A group gives its tags a colour, and they sort first.";
        rows.push(
            list_row("tag-groups-none", cx)
                .child(meta(words, cx))
                .into_any_element(),
        );
    }
    let add = anchor(
        "tag-group-new",
        Button::new("tag-group-new")
            .icon(IconName::Plus)
            .label("Add group")
            .outline()
            .small()
            .disabled(list.len() >= MAX_GROUPS)
            .on_click(cx.listener(|app, _, window, cx| app.add_tag_group(window, cx))),
    );
    let section = div()
        .id("tag-groups")
        .test_support()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_title_help("Tag groups", "tag-groups", cx))
        .child(boxed_list(None, rows, cx))
        .child(div().flex().child(add));
    Some(anchor("tag-groups", section).into_any_element())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{with_changed, with_new, with_tags, without};
    use mezzotint_core::labels::{Colour, TagGroup};

    fn g(id: &str, tags: &[&str]) -> TagGroup {
        TagGroup {
            id: id.into(),
            name: id.into(),
            colour: Colour::Red,
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    #[test]
    fn list_maths() {
        let list = vec![g("aaaaaaaa", &["x", "y"]), g("bbbbbbbb", &["z"])];
        let moved = with_tags(&list, 1, &["z".into(), "x".into()]);
        assert_eq!(moved[0].tags, ["y"], "x moved to the second group");
        assert_eq!(moved[1].tags, ["z", "x"]);
        assert!(with_changed(&list, "aaaaaaaa", |g| g.colour = Colour::Red).is_none());
        assert_eq!(
            with_changed(&list, "aaaaaaaa", |g| g.colour = Colour::Blue).unwrap()[0].colour,
            Colour::Blue
        );
        assert_eq!(without(&list, "aaaaaaaa").unwrap().len(), 1);
        assert!(without(&list, "zzzzzzzz").is_none());
        let added = with_new(&list).unwrap();
        assert_eq!((added.len(), added[2].name.as_str()), (3, "New group"));
    }
}
