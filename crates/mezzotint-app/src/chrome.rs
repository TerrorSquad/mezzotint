//! Pieces every screen shares, so a style lives in one place.

use crate::look;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::empty::{Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::select::Select;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, Stateful, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    Window, div, px, rems,
};

/// Tabular figures: counts that change in place (a badge, a toolbar's count, a card's meta) keep their width, so the
/// row beside them never shifts as they tick.
pub fn tabular() -> gpui_kit::FontFeatures {
    static TNUM: std::sync::LazyLock<gpui_kit::FontFeatures> =
        std::sync::LazyLock::new(|| gpui_kit::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])));
    TNUM.clone()
}

/// The nav row's corner radius, from the radius table (controls).
pub const NAV_RADIUS: Pixels = px(6.);

/// On macOS the title bar is the window's own top band, as Finder and Photos have it: the traffic lights sit in the
/// sidebar's top (or at a bar's leading edge when no sidebar shows) and a bar's empty space drags the window.
pub const UNIFIED: bool = cfg!(target_os = "macos");
/// Where the traffic lights sit when the window opens: centred on the comfortable toolbar's 48 px. The root moves
/// them to `lights_at` when the toolbar's height changes (Compact, a zoom).
pub const LIGHTS_AT: (Pixels, Pixels) = (px(18.), px(17.));
/// The traffic lights' own height, for centring them on a bar.
const LIGHTS_HIGH: f32 = 14.;

/// Where the traffic lights sit to be centred on a toolbar `toolbar` high.
#[must_use]
pub fn lights_at(toolbar: Pixels) -> (Pixels, Pixels) {
    (LIGHTS_AT.0, px(((f32::from(toolbar) - LIGHTS_HIGH) / 2.).round()))
}
/// The room the traffic lights take at a bar's leading edge.
pub const LIGHTS_ROOM: Pixels = px(80.);

/// Whether this frame's bars leave the lights their room: unified, and no sidebar under them, out of full screen. The
/// root sets it each frame.
#[derive(Default)]
pub struct LightsInset(pub bool);

impl gpui_kit::Global for LightsInset {}

/// The room a bar leaves at its leading edge for the traffic lights this frame, if any.
pub fn lights_room(cx: &App) -> Option<Pixels> {
    cx.try_global::<LightsInset>().filter(|l| l.0).map(|_| LIGHTS_ROOM)
}

/// `d` as a piece of the title bar: pressed, it drags the window, and a double click zooms it as the system's own bar
/// does. Only empty space: a press on a button inside would start a drag and lose the click. Not in a test build,
/// whose test window can't move (GPUI's test platform panics) and where the crawler presses anywhere.
#[must_use]
pub fn drag_area(d: Div) -> Div {
    if !UNIFIED || cfg!(feature = "test-support") {
        return d;
    }
    d.on_mouse_down(gpui_kit::MouseButton::Left, |e, window, _| {
        if e.click_count == 2 {
            window.titlebar_double_click();
        } else {
            window.start_window_move();
        }
    })
}

/// A focus handle kept across frames under `id`, so a hand-built control is a tab stop that Enter and Space click,
/// and tests can ask whether it has the keyboard.
pub fn keyed_focus(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(id.into(), cx, |_, cx| cx.focus_handle().tab_index(0).tab_stop(true))
        .read(cx)
        .clone()
}

/// The Title role: section and panel titles.
pub fn section_title(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    div()
        .text_size(rems(1.125))
        .font_weight(FontWeight::SEMIBOLD)
        // UI tests find it (nothing in the app's own build)
        .child(text.clone().test_text(text))
}

/// A screen's top row at the density's height: the title, its muted meta, then the actions on the right.
///
/// When the row is short of room the count (`meta`) gives way first, whole (never cut mid-word), then the title's words after its
/// first (to an ellipsis) and the search; the first word (up to 10 rem) gives way last, so the screen is still named
/// at 150 % or with Larger text, and the actions on the right always stay in the window.
pub fn toolbar(
    title: impl Into<SharedString>,
    meta: Option<SharedString>,
    actions: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> Div {
    let title: SharedString = title.into();
    let (first, rest) = match title.split_once(' ') {
        Some((first, rest)) => (SharedString::from(first.to_string()), Some(format!(" {rest}"))),
        None => (title.clone(), None),
    };
    let styled = |d: Div| d.text_size(rems(1.125)).font_weight(FontWeight::SEMIBOLD);
    let mut first_word = styled(div());
    // the last thing to give way: only once the count, the rest of the title and the search are as small as they
    // go, and then only so far that the actions stay in the window (the widest sidebar with Larger text)
    first_word.style().flex_shrink = Some(0.001);
    let first = first_word
        .id("toolbar-title")
        .min_w_0()
        .max_w(rems(10.))
        .truncate()
        .child(first)
        .test_support()
        // the whole title for the UI tests (nothing in the app's own build)
        .test_text(title.clone())
        .into_any_element();
    let rest = rest.map(|rest| {
        // the bar's gap stands between its children: the rest of the title sits against the first word instead
        styled(div())
            .id("toolbar-title-rest")
            .ml(rems(-0.75))
            .min_w_0()
            .truncate()
            .child(rest)
            .into_any_element()
    });
    let theme = cx.theme();
    let meta = meta.map(|meta| {
        // it shrinks first and hardest (see above), and shows whole or not at all, never cut mid-word ("7 addre"):
        // short of room the text wraps to a second line, under the bar's height and clipped, behind a first line
        // held open by a bar-high strut of no width
        let text = div()
            .id("toolbar-meta-text")
            .flex_shrink_0()
            .whitespace_nowrap()
            .child(meta)
            .test_support();
        let mut count = div()
            .id("toolbar-meta")
            .min_w_0()
            .h_full()
            .flex()
            .flex_wrap()
            .items_center()
            .content_start()
            .overflow_hidden()
            .text_size(rems(0.875))
            .text_color(theme.muted_foreground)
            .font_features(tabular())
            .child(div().h_full())
            .child(text);
        count.style().flex_shrink = Some(1000.);
        count.test_support().into_any_element()
    });
    bar_row([Some(first), rest, meta].into_iter().flatten(), actions, cx)
}

/// A grid's top row while picking: "N selected" stands in for the screen's title, whole (the search gives way
/// instead), then the bar of what acts on the picks.
pub fn picking_toolbar(picked: usize, actions: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    let title = div()
        .id("picking-title")
        .flex_shrink_0()
        .child(section_title(format!("{picked} selected")))
        .test_support()
        .into_any_element();
    bar_row([title], actions, cx)
}

/// What goes at the left end of every toolbar: a folded sidebar's unfold button (and the ☰ on Linux), and on a
/// sub-screen its **Back** to the screen above (review 2026-12-11 N2). The root sets it each frame, before the screens
/// draw, and `None` when neither applies; the buttons are made fresh by each toolbar that draws them, so a screen's own
/// code never names them.
#[derive(Default)]
pub struct ToolbarLead(pub Option<std::rc::Rc<dyn Fn() -> Vec<AnyElement>>>);

impl gpui_kit::Global for ToolbarLead {}

/// Whether the first-run welcome is drawn this frame (set with `ToolbarLead`): its **Take the tour** is then the
/// window's one primary button, so a screen's own empty state draws its actions outline (review 2026-12-02).
#[derive(Default)]
pub struct WelcomeUp(pub bool);

impl gpui_kit::Global for WelcomeUp {}

/// `WelcomeUp`, false before the first frame sets it.
pub fn welcome_up(cx: &gpui_kit::App) -> bool {
    cx.try_global::<WelcomeUp>().is_some_and(|w| w.0)
}

fn bar_row(
    title: impl IntoIterator<Item = AnyElement>,
    actions: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> Div {
    let lead = cx
        .try_global::<ToolbarLead>()
        .and_then(|l| l.0.as_ref())
        .map_or_else(Vec::new, |make| make());
    let theme = cx.theme();
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .h(look::current(cx).metrics().toolbar)
        .px_3()
        .when_some(lights_room(cx), Styled::pl)
        .border_b_1()
        .border_color(theme.border)
        .children(lead)
        .children(title)
        .child(drag_area(div().flex_1().h_full()))
        .children(actions)
}

/// A key drawn as a key: a cap with a field's edge, at body size, a speck of punctuation named beside itself
/// (`actions::key_name`: a backtick reads "Backtick" and the key). `key` is as the platform writes it
/// (`Kbd::format`).
pub fn keycap(key: &str, cx: &App) -> Div {
    let theme = cx.theme();
    let name = crate::actions::key_name(key);
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(rems(1.5))
        .min_w(rems(2.))
        .px_1p5()
        .rounded(px(4.))
        .border_1()
        .border_b_2()
        .border_color(theme.input)
        .bg(theme.background)
        .text_size(rems(0.875))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.foreground)
        .whitespace_nowrap()
        .child(text(name))
}

/// `keycap` for a bound keystroke.
pub fn keycap_for(stroke: &gpui_kit::Keystroke, cx: &App) -> Div {
    keycap(&gpui_kit::component::kbd::Kbd::format(stroke), cx)
}

/// The line under a toolbar while its search box holds text that doesn't parse: what is wrong and where. The grid
/// keeps its last good result meanwhile.
pub fn search_error(filter: &crate::listing::SearchState, cx: &App) -> Option<AnyElement> {
    let line = filter.error_line()?;
    let theme = cx.theme();
    Some(
        div()
            .id("search-error")
            .flex_shrink_0()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .text_size(rems(0.875))
            .text_color(theme.danger)
            .child(line.clone().test_text(line))
            .test_support()
            .into_any_element(),
    )
}

/// A small ghost button showing only an icon. The tooltip is also its accessible name, since there is no label.
pub fn icon_button(id: impl Into<ElementId>, icon: impl Into<Icon>, tooltip: &'static str) -> Button {
    let id = id.into();
    crate::qa::note(&id, crate::qa::Kind::Button, None);
    Button::new(id)
        .icon(icon.into())
        .ghost()
        .compact()
        .tooltip(tooltip)
        .accessibility_label(tooltip)
}

/// A button the control registry lists (`qa::note`): what a button outside the other helpers is made with.
#[must_use]
pub fn button(id: impl Into<ElementId>, kind: crate::qa::Kind) -> Button {
    let id = id.into();
    crate::qa::note(&id, kind, None);
    Button::new(id)
}

/// An on/off switch, noted for QA like `button` (a row's own switch: Sites' definitions, a site's source tags).
pub fn switch(id: impl Into<ElementId>) -> gpui_kit::component::switch::Switch {
    let id = id.into();
    crate::qa::note(&id, crate::qa::Kind::Toggle, None);
    gpui_kit::component::switch::Switch::new(id)
}

/// A command on a list row (Retry, Open, Restore, Run now, Grant…): a small outline button with its label, the one
/// treatment every row's actions share, so none reads as a plain label (review 2026-12-11, K1). Noted for QA like
/// `button`. A row's commit is never primary: primary is a decision area's default, the one Enter runs.
#[must_use]
pub fn row_action(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, crate::qa::Kind::Button).label(label).small().outline()
}

/// A row's standing action, one every row has (Show log): quiet beside the row's `row_action`, so each row has one
/// focal button.
#[must_use]
pub fn row_quiet(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, crate::qa::Kind::Button).label(label).small().ghost()
}

/// A select named `id` (its element id and the registry's), in place of gpui-kit's per-entity one, and `label` for a
/// screen reader: a select's placeholder and value say what it holds, not what it is.
#[must_use]
pub fn select<D>(id: &'static str, label: &'static str, select: Select<D>) -> Select<D>
where
    D: gpui_kit::component::searchable_list::SearchableListDelegate + 'static,
    <D::Item as gpui_kit::component::searchable_list::SearchableListItem>::Value: PartialEq + Clone,
{
    crate::qa::note(&ElementId::from(id), crate::qa::Kind::Field, None);
    select.id(id).accessibility_label(label)
}

/// An icon button for a registry action: its icon, accessible name and tooltip come from the table entry, and the
/// tooltip shows the key bound to it now (a `Kbd`), so a button never names an action unlike the keys and menus do.
#[must_use]
pub fn action_button(id: impl Into<ElementId>, action: &'static str) -> Button {
    let icon = crate::actions::find(action).and_then(|d| d.icon);
    action_button_bare(id, action).when_some(icon, Button::icon)
}

/// `action_button` without its icon, for a caller that draws the icon itself (`foot_icon`).
fn action_button_bare(id: impl Into<ElementId>, action: &'static str) -> Button {
    let def = crate::actions::find(action);
    debug_assert!(def.is_some(), "{action} isn't in the action table");
    let id = id.into();
    crate::qa::note(&id, crate::qa::Kind::Button, Some(action));
    let button = Button::new(id).ghost().compact();
    let Some(def) = def else { return button };
    button
        .tooltip_with_action(def.label, &*(def.make)(), def.context)
        .accessibility_label(def.label)
}

/// `button` drawn `side` square with `icon` at 9/16 of it: the sidebar foot's icon buttons, 32 px with 18 px icons at
/// the comfortable density (`side` is `Metrics::nav_row`). Built as a child, since a button's own icon is sized from
/// the button (three quarters of it).
#[must_use]
pub fn foot_icon(button: Button, icon: impl Into<Icon>, side: Pixels) -> Button {
    button
        .with_size(gpui_kit::component::Size::Size(side))
        .w(side)
        .h(side)
        .child(icon.into().with_size(gpui_kit::component::Size::Size(side * 0.5625)))
}

/// `action_button` at the sidebar foot's size (`foot_icon`), the registry's icon.
#[must_use]
pub fn foot_action(id: impl Into<ElementId>, action: &'static str, side: Pixels) -> Button {
    let button = action_button_bare(id, action);
    match crate::actions::find(action).and_then(|d| d.icon) {
        Some(icon) => foot_icon(button, icon, side),
        None => button,
    }
}

/// `action_button` for an on/off action, its tooltip saying which it is now ("Blur thumbnails (on)").
pub fn action_toggle(id: impl Into<ElementId>, action: &'static str, on: bool) -> Button {
    let id = id.into();
    crate::qa::note(&id, crate::qa::Kind::Toggle, Some(action));
    let button = action_button(id, action).selected(on).toggled(on);
    let Some(def) = crate::actions::find(action) else {
        return button;
    };
    let state = if on { "on" } else { "off" };
    button.tooltip_with_action(format!("{} ({state})", def.label), &*(def.make)(), def.context)
}

/// Opens the guide's page `page` (`site::GUIDE`) in the browser: what a `?` and a Learn more do.
pub fn open_help(page: &'static str) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        let action = crate::actions::OpenHelp { page: page.into() };
        window.dispatch_action(Box::new(action), cx);
    }
}

/// The small `?` beside a tricky control, opening its guide page; named "Guide: <page>", its id `help-<name>`.
#[must_use]
pub fn help_link(name: &str, page: &'static str) -> Button {
    let words = page.replace('-', " ");
    let label = format!("Guide: {}{}", words[..1].to_uppercase(), &words[1..]);
    // named for its place, not its page: two `?` on one screen may open the same page
    let id = ElementId::from(SharedString::from(format!("help-{name}")));
    crate::qa::note(&id, crate::qa::Kind::Link, Some("app.open_help"));
    Button::new(id)
        .icon(gpui_kit::assets::IconName::CircleQuestionMark)
        .ghost()
        .xsmall()
        .tooltip(label.clone())
        .accessibility_label(label)
        .on_click(open_help(page))
}

/// A section title with its `?` beside it.
#[must_use]
pub fn section_title_help(title: &'static str, page: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(section_title(title))
        .child(help_link(&title.to_lowercase().replace(' ', "-"), page))
}

/// What an empty screen says: an icon, a title, what the screen is for, then the one next step (and a Learn more, to the guide).
pub fn empty_state(
    icon: impl Into<Icon>,
    title: &str,
    body: &str,
    actions: impl IntoIterator<Item = Button>,
) -> AnyElement {
    empty(icon, title, body, actions).into_any_element()
}

/// An empty state's quiet link to the guide's page that says more, in the browser.
#[must_use]
pub fn learn_more(page: &'static str) -> Button {
    let id = ElementId::from(SharedString::from(format!("learn-{page}")));
    crate::qa::note(&id, crate::qa::Kind::Link, Some("app.open_help"));
    Button::new(id).label("Learn more").link().on_click(open_help(page))
}

/// The bar that stands in for a grid's toolbar buttons while picking: the most used actions with their names, a
/// More menu (`more`) for the rest, and Done. The count is the toolbar's title (`picking_toolbar`).
pub fn bulk_bar(buttons: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    div()
        .id("bulk-bar")
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .children(buttons)
        .test_support()
        .into_any_element()
}

/// The bulk bar's More button (`bulk-more`): a menu of registry ids (`"-"` a separator) run on `target`, each row
/// greyed out while `enabled` says it can't act on the picks.
pub fn bulk_more(
    ids: Vec<&'static str>,
    target: FocusHandle,
    enabled: impl Fn(&str, &App) -> bool + 'static,
) -> AnyElement {
    crate::qa::note(&ElementId::from("bulk-more"), crate::qa::Kind::Menu, None);
    Button::new("bulk-more")
        .icon(gpui_kit::assets::IconName::Ellipsis)
        .accessibility_label("More")
        .tooltip("More")
        .ghost()
        .compact()
        .flex_shrink_0()
        .dropdown_menu(move |menu, _, cx| crate::actions::menu(menu, &ids, &target, |id| enabled(id, cx), cx))
        .into_any_element()
}

/// The drag box over a grid, in the theme's selection colour; `rect` is in the grid area's own coordinates.
pub fn select_box(rect: gpui_kit::Bounds<f32>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .absolute()
        .left(px(rect.origin.x))
        .top(px(rect.origin.y))
        .w(px(rect.size.width))
        .h(px(rect.size.height))
        .bg(theme.selection.opacity(0.3))
        .border_1()
        .border_color(theme.selection)
        .debug_selector(|| "select-box".into())
        .into_any_element()
}

/// What an edit did, a small floating card (the app draws it over the content column's foot, so it moves nothing),
/// with an Undo button after a set-aside (or **Show in Downloads** after a download started elsewhere); the app
/// takes it away.
pub fn toast(
    words: impl Into<SharedString>,
    on_undo: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    action: Option<(
        &'static str,
        &'static str,
        impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    )>,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("toast")
        .flex()
        .items_center()
        .gap_3()
        .max_w(rems(40.))
        .pl_4()
        .pr_2()
        .py_2()
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius_lg)
        .shadow_lg()
        // the card takes clicks: nothing under it reacts to one aimed at it
        .occlude()
        .child(div().min_w_0().child(text(words)))
        .when_some(on_undo, |d, on_undo| {
            d.child(
                Button::new("toast-undo")
                    .label("Undo")
                    .outline()
                    .small()
                    .on_click(on_undo),
            )
        })
        .when_some(action, |d, (id, label, go)| {
            d.child(Button::new(id).label(label).outline().small().on_click(go))
        })
        .child(
            icon_button("dismiss-toast", gpui_kit::assets::IconName::Close, "Dismiss")
                .small()
                .on_click(on_close),
        )
        .test_support()
        .into_any_element()
}

/// The empty state's parts, in the theme's colours.
/// Plain text that the tests' painted-text record can read.
fn plain(text: &str) -> impl IntoElement {
    let text = SharedString::from(text.to_string());
    text.clone().test_text(text)
}

fn empty(icon: impl Into<Icon>, title: &str, body: &str, actions: impl IntoIterator<Item = Button>) -> Empty {
    let actions: Vec<Button> = actions.into_iter().collect();
    crate::qa::note_empty(title, body, actions.len());
    Empty::new()
        .border_0()
        .header(
            EmptyHeader::new()
                // framed, so the icon reads as the state's picture rather than a stray glyph above the text
                .media(
                    EmptyMedia::new()
                        .with_variant(gpui_kit::component::empty::EmptyMediaVariant::Icon)
                        .size_12()
                        .child(icon.into().size(rems(1.5))),
                )
                // recorded for the tests that read what an empty state says (nothing in the app's own build)
                .title(EmptyTitle::new().text_size(rems(1.125)).child(plain(title)))
                .description(EmptyDescription::new().child(plain(body))),
        )
        .when(!actions.is_empty(), |e| {
            e.content(EmptyContent::new().child(div().flex().items_center().gap_4().children(actions)))
        })
}

/// An empty state on the viewer's stage, which is dark in both themes: the viewer's fixed light-on-dark palette, so
/// it never shows a light card or grey text on near-black in the Light theme.
pub fn stage_empty(icon: impl Into<Icon>, title: &str, body: &str, action: Option<Button>) -> AnyElement {
    crate::qa::note_empty(title, body, usize::from(action.is_some()));
    Empty::new()
        .border_0()
        .text_color(look::CHROME_FG)
        .header(
            EmptyHeader::new()
                .media(
                    EmptyMedia::new()
                        .bg(look::CHROME_HOVER)
                        .text_color(look::CHROME_FG)
                        .child(icon.into().size(rems(2.))),
                )
                .title(
                    EmptyTitle::new()
                        .text_size(rems(1.125))
                        .text_color(look::CHROME_FG)
                        .child(title.to_string()),
                )
                .description(
                    EmptyDescription::new()
                        .text_color(look::CHROME_MUTED)
                        .child(body.to_string()),
                ),
        )
        .when_some(action, |e, action| e.content(EmptyContent::new().child(action)))
        .into_any_element()
}

/// Rows grouped in one rounded card on the surface colour, a hairline between them (libadwaita's boxed list).
pub fn boxed_list(title: Option<&str>, rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    boxed(title, rows, false, cx)
}

/// A boxed list inside a dialog (`dialog_card`): its corner a step inside the dialog's, so it reads as part of the
/// dialog, not a second card on it.
pub fn dialog_list(title: Option<&str>, rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    boxed(title, rows, true, cx)
}

fn boxed(title: Option<&str>, rows: impl IntoIterator<Item = AnyElement>, inset: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let card = div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(crate::warmth::list_radius(crate::warmth::flat(cx), inset, theme))
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary)
        .children(rows.into_iter().enumerate().map(|(i, row)| {
            div()
                .when(i > 0, |d| d.border_t_1().border_color(theme.border))
                .child(row)
        }));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .when_some(title, |d, t| d.child(section_title(t.to_string())))
        .child(card)
}

/// A boxed list's row: a label on the left, its control on the right, padded by density, tinted on hover.
pub fn list_row(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    let pad = look::current(cx).metrics().row_pad_y;
    let hover = cx.theme().sidebar_accent;
    let id = id.into();
    crate::qa::note(&id, crate::qa::Kind::Row, None);
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .px_4()
        .py(pad)
        .hover(move |s| s.bg(hover))
}

/// A boxed list's row that acts when clicked: a tab stop that Enter and Space press, with the focus ring, and a
/// button named `label` to a screen reader (a plain `list_row` is a container its controls sit in).
pub fn pressable_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::base::ObservedElement<Stateful<Div>> {
    let id = id.into();
    let focus = keyed_focus(id.clone(), window, cx);
    let ring = cx.theme().ring;
    list_row(id, cx)
        // observed before the focus binding, so tests can ask whether the row has the keyboard
        .test_support()
        .track_focus(&focus)
        .tab_index(0)
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(move |s| s.border_color(ring))
        .role(gpui_kit::Role::Button)
        .aria_label(label)
        .cursor_pointer()
}

/// The notice: an inline row on the muted colour with an icon, the text and a close button.
pub fn banner(
    icon: impl Into<Icon>,
    text: impl Into<SharedString>,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("notice")
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .bg(theme.muted)
        .border_b_1()
        .border_color(theme.border)
        .child(icon.into().text_color(theme.muted_foreground))
        .child(div().flex_1().child(text.into()))
        .child(
            icon_button("dismiss-notice", gpui_kit::assets::IconName::Close, "Dismiss")
                .small()
                .on_click(on_close),
        )
        .into_any_element()
}

/// A startup screen: one bordered card in the middle of the window, scrolling when the window is short.
pub fn centred_card(
    icon: impl Into<Icon>,
    title: &str,
    children: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("startup")
        .size_full()
        .overflow_y_scroll()
        .child(
            div().min_h_full().flex().items_center().justify_center().p_6().child(
                div()
                    .id("startup-card")
                    .w(rems(32.))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_6()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.secondary)
                    .child(icon.into().size(rems(2.)).text_color(theme.muted_foreground))
                    .child(
                        div()
                            .text_size(rems(1.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            // UI tests find it (nothing in the app's own build)
                            .child(SharedString::from(title.to_string()).test_text(title.to_string())),
                    )
                    .children(children)
                    // findable by UI tests (a no-op in the app's own build)
                    .test_support(),
            ),
        )
        .into_any_element()
}

/// A dialog's card over the window: the popover's corner, fill, text colour and shadow, and the warmer look's band
/// across its top (`warmth::dialog`). The one place a dialog's surface is styled; an edge a dialog draws of its own
/// stays its own.
pub fn dialog_card<E: Styled>(d: E, cx: &App) -> E {
    let theme = cx.theme();
    let s = crate::warmth::dialog(crate::warmth::flat(cx), theme);
    let d = d.rounded(s.radius).bg(s.bg).text_color(theme.popover_foreground);
    let d = match s.border {
        Some(edge) => d.border_1().border_color(edge),
        None => d,
    };
    if s.raised { d.shadow_xl() } else { d.shadow_lg() }
}

/// A path or other machine text, in the mono font on a muted rounded box.
pub fn path_box(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .px_3()
        .py_2()
        .rounded(theme.radius)
        .bg(theme.muted)
        .text_size(rems(0.875))
        .font_family(theme.mono_font_family.clone())
        .text_color(theme.muted_foreground)
        .child(text.into())
        .into_any_element()
}

/// A card's buttons, right-aligned; the caller puts the primary last.
pub fn button_row(buttons: impl IntoIterator<Item = Button>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap_2()
        .pt_2()
        .children(buttons)
        .into_any_element()
}

/// Plain text that UI tests can find among the painted text (nothing more in the app's own build).
pub fn text(text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    text.clone().test_text(text)
}

/// The muted Meta role: hints and secondary lines.
pub fn meta(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .text_size(rems(0.875))
        .text_color(cx.theme().muted_foreground)
        .child({
            let text = text.into();
            text.clone().test_text(text)
        })
        .into_any_element()
}

/// A sidebar section's line while it holds nothing: what it is for, in the muted role, and a click on it makes the
/// first one (`make`, a registry action), so an empty heading never reads as a dead end.
pub fn sidebar_hint(
    id: &'static str,
    hint: &'static str,
    make: fn() -> Box<dyn gpui_kit::Action>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (muted, fg) = (theme.muted_foreground, theme.foreground);
    div()
        .id(id)
        .test_support()
        .px_2()
        .text_size(rems(0.8125))
        .text_color(muted)
        .cursor_pointer()
        .hover(move |s| s.text_color(fg))
        .on_click(move |_, window, cx| window.dispatch_action(make(), cx))
        .child(text(hint))
        .into_any_element()
}

/// A small muted label over a group of sidebar rows (Library, Get, Tidy).
pub fn sidebar_group(label: &'static str, cx: &App) -> AnyElement {
    div()
        .id(SharedString::from(format!("group-{}", label.to_lowercase())))
        .test_support()
        .px_2()
        .pt_2()
        .text_size(rems(0.75))
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().muted_foreground)
        .child(text(label))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{centred_card, toolbar};
    use crate::look::{self, Density, Look};
    // not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
    use gpui_kit::assets::IconName;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
        TestSupportExt as _, Window, WindowAppearance, div, px,
    };

    struct Shell;

    impl Render for Shell {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("bar")
                        .test_support()
                        .child(toolbar("Title", Some("3 pictures".into()), [], cx)),
                )
                .child(centred_card(IconName::KeyRound, "Key needed", [], cx))
        }
    }

    /// The toolbar takes the density's height, so every screen's top row lines up; the startup card sits centred.
    /// The traffic lights' resting place at the comfortable bar is the one the window opens with, and they stay
    /// centred on a shorter or taller bar.
    #[test]
    fn lights_centre_on_the_bar() {
        assert_eq!(super::lights_at(gpui_kit::px(48.)), super::LIGHTS_AT);
        assert_eq!(super::lights_at(gpui_kit::px(40.)).1, gpui_kit::px(13.));
        assert_eq!(super::lights_at(gpui_kit::px(72.)).1, gpui_kit::px(29.));
    }

    #[gpui_kit::test]
    fn toolbar_follows_density(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        for (density, want) in [(Density::Comfortable, 48.), (Density::Compact, 40.)] {
            cx.update(|cx| {
                let look = Look {
                    density,
                    ..Look::default()
                };
                look::apply(look, WindowAppearance::Light, cx);
            });
            let (_, cx) = cx.add_window_view(|_, _| Shell);
            cx.update(|window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find("bar").bounds().size.height, px(want), "{density:?}");
                let card = window.find("startup-card").bounds();
                let (left, right) = (card.left(), window.viewport_size().width - card.right());
                assert!((left - right).abs() < px(1.), "centred: {left:?} vs {right:?}");
            });
        }
    }
}
