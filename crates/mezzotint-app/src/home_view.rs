//! **Home** (M46, decision 7): what to look at next. Shelves of gallery covers, each one row of as many as fit (at
//! most `MAX_CARDS`): **Continue** (galleries with a saved place), **New since you last looked**, **Recently added**
//! (minus what New shows) and **Starred**, then one **Surprise me** card. A shelf with nothing to show is left out.
//!
//! Every shelf comes from `OpenLibrary`'s listings (the one `Shown` chokepoint), built in one background task; the
//! newest build wins. The view lives only while Home shows (the app lets it go off the screen, at a lock and a close);
//! its covers come from its own small `Thumbs`, so blur and face blur apply as on Galleries. No stored data of its own.

use crate::chrome;
use crate::grid_layout::{self, Layout};
use crate::look;
use crate::privacy::{Reveal, pointer_watch};
use crate::qa::Kind;
use crate::screens;
use crate::thumbs::{Thumbs, Tile};
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Bounds, Context, ElementId, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Pixels, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, WeakEntity, Window, canvas, div, img,
    px, rems,
};
use mezzotint_core::gallery::GallerySummary;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::places::PlaceWriter;
use std::collections::HashSet;
use std::sync::Arc;

/// The most covers a shelf draws: fewer when fewer fit in one row.
pub const MAX_CARDS: usize = 12;

/// A card was clicked: open this gallery (its folder name).
pub struct OpenGallery(pub String);

/// A Continue card was clicked: resume this gallery where it was left, as **Continue where I was** does.
pub struct ContinueGallery(pub String);

/// A shelf's **Show all**: Galleries searched by this text, as if typed (empty: every gallery).
pub struct ShowAll(pub &'static str);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfKind {
    Continue,
    New,
    Recent,
    Starred,
}

impl ShelfKind {
    /// Its heading.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            ShelfKind::Continue => "Continue",
            ShelfKind::New => "New since you last looked",
            ShelfKind::Recent => "Recently added",
            ShelfKind::Starred => "Starred",
        }
    }

    /// The word in its element ids: `home-card-<id>-<n>`, `home-show-all-<id>`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            ShelfKind::Continue => "continue",
            ShelfKind::New => "new",
            ShelfKind::Recent => "recent",
            ShelfKind::Starred => "starred",
        }
    }

    /// What its **Show all** searches Galleries for. Continue has none: no search says "has a place".
    #[must_use]
    pub fn show_all(self) -> Option<&'static str> {
        match self {
            ShelfKind::Continue => None,
            ShelfKind::New => Some("unseen"),
            ShelfKind::Recent => Some(""),
            ShelfKind::Starred => Some("starred:yes"),
        }
    }
}

/// One shelf: its kind and its galleries, at most `MAX_CARDS`, in the order drawn.
#[derive(Debug, Clone)]
pub struct Shelf {
    pub kind: ShelfKind,
    pub galleries: Vec<GallerySummary>,
}

/// The shelves from the listings (pure): `all` as `galleries()` lists them (newest first), the folder names `unseen`
/// matches, the starred galleries, and whether a gallery has a saved place. Empty shelves are left out.
#[must_use]
pub fn shelves<S: std::hash::BuildHasher>(
    all: &[GallerySummary],
    unseen: &HashSet<String, S>,
    starred: Vec<GallerySummary>,
    placed: impl Fn(&str) -> bool,
) -> Vec<Shelf> {
    let take = |it: &mut dyn Iterator<Item = &GallerySummary>| it.take(MAX_CARDS).cloned().collect::<Vec<_>>();
    let rows = [
        (ShelfKind::Continue, take(&mut all.iter().filter(|g| placed(&g.name)))),
        (
            ShelfKind::New,
            take(&mut all.iter().filter(|g| unseen.contains(&g.name))),
        ),
        // what New shows isn't shown twice
        (
            ShelfKind::Recent,
            take(&mut all.iter().filter(|g| !unseen.contains(&g.name))),
        ),
        (ShelfKind::Starred, starred.into_iter().take(MAX_CARDS).collect()),
    ];
    rows.into_iter()
        .filter(|(_, g)| !g.is_empty())
        .map(|(kind, galleries)| Shelf { kind, galleries })
        .collect()
}

/// The shelves read from the library (off the UI thread): every list through its listing functions, so what is out
/// of sight is on no shelf.
fn build(lib: &OpenLibrary, places: &PlaceWriter) -> Result<Vec<Shelf>, LibraryError> {
    let all = lib.galleries()?;
    let unseen_q = mezzotint_core::query::parse("unseen").expect("a fixed query parses");
    let unseen = lib.galleries_matching(&unseen_q, &jiff::ZonedDateTime::now())?;
    let starred = lib.starred_galleries()?;
    Ok(shelves(&all, &unseen, starred, |g| places.get(g).is_some()))
}

pub struct HomeView {
    lib: Arc<OpenLibrary>,
    /// Each gallery's place, as the app's writer holds it (read at open, plus what this session left).
    places: Arc<PlaceWriter>,
    pub thumbs: Entity<Thumbs>,
    pub shelves: Vec<Shelf>,
    /// The first build has landed.
    pub loaded: bool,
    /// A build that failed: its words.
    pub problem: Option<String>,
    /// A build is running on a background thread.
    loading: bool,
    /// A refresh was asked for while one ran: built once more after it, so the change shows.
    again: bool,
    /// Builds started so far (tests check refreshes asked for together build once more, not once each).
    pub builds: usize,
    /// Thumbnail blur: a cover shows its placeholder until hovered.
    pub reveal: Reveal,
    /// The shelves' width as last laid out (none before the first frame).
    width: Option<f32>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OpenGallery> for HomeView {}
impl EventEmitter<ContinueGallery> for HomeView {}
impl EventEmitter<ShowAll> for HomeView {}

impl HomeView {
    pub fn new(
        lib: Arc<OpenLibrary>,
        places: Arc<PlaceWriter>,
        blur: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            // coming back to the window picks up what changed meanwhile, and blur returns while it is behind
            cx.observe_window_activation(window, |this, window, cx| {
                this.reveal.set_active(window.is_window_active());
                if window.is_window_active() {
                    this.refresh(cx);
                }
                cx.notify();
            }),
        ];
        let mut view = HomeView {
            thumbs: cx.new(|cx| Thumbs::with_caps(lib.clone(), 128, 128).knobs(cx)),
            lib,
            places,
            shelves: Vec::new(),
            loaded: false,
            problem: None,
            loading: false,
            again: false,
            builds: 0,
            reveal: Reveal::new(blur, window.is_window_active()),
            width: None,
            _subscriptions: subscriptions,
        };
        view.refresh(cx);
        view
    }

    /// Builds the shelves again in one background task; the ones shown stay until the new ones land. Asked again
    /// while one runs, it builds once more after it (never two at once). One built under another view (a reveal
    /// ended, Safe mode on) is built again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            self.again = true;
            return;
        }
        self.loading = true;
        self.builds += 1;
        let (lib, places) = (self.lib.clone(), self.places.clone());
        let sight = lib.sight_generation();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let built = cx
                .background_spawn({
                    let lib = lib.clone();
                    async move { build(&lib, &places) }
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.loading = false;
                if std::mem::take(&mut v.again) || lib.sight_generation() != sight {
                    return v.refresh(cx);
                }
                match built {
                    Ok(s) => {
                        v.shelves = s;
                        v.problem = None;
                    }
                    Err(e) => v.problem = Some(e.to_string()),
                }
                v.loaded = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// Each shelf's covers drawn now: one row of up to `MAX_CARDS` square cells at the gallery card's width
    /// (`grid_layout::rows`, its first row only), and their side.
    fn row(&self, cx: &gpui_kit::App) -> (usize, f32) {
        let m = look::current(cx).metrics();
        let gap = f32::from(m.card_gap);
        // before the first layout, a window's worth
        let width = self.width.unwrap_or(4. * (m.card_width + gap) + gap);
        let first = grid_layout::rows(&[1.; MAX_CARDS], width, m.card_width, gap, Layout::Square)
            .into_iter()
            .next();
        first.map_or((1, m.card_width), |r| (r.widths.len().max(1), r.widths[0]))
    }

    /// Notes the shelves' width as laid out; a change draws again with it.
    fn width_watch(view: WeakEntity<Self>) -> impl IntoElement {
        canvas(
            move |bounds: Bounds<Pixels>, window, cx| {
                let w = bounds.size.width.as_f32();
                let changed = view
                    .update(cx, |v, _| {
                        let changed = v.width.is_none_or(|old| (old - w).abs() > 0.5);
                        v.width = Some(w);
                        changed
                    })
                    .unwrap_or(false);
                if changed {
                    let view = view.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = view.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// One gallery's card: its cover (through blur and face blur) and title. `k` is its place among every card drawn,
    /// for blur's hover.
    fn card(
        &self,
        (kind, j, k): (ShelfKind, usize, usize),
        side: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let g = &self
            .shelves
            .iter()
            .find(|s| s.kind == kind)
            .expect("a drawn kind")
            .galleries[j];
        let tile = g
            .cover
            .as_deref()
            .map(|c| self.thumbs.update(cx, |t, _| self.reveal.painted(k, t, &g.name, c)));
        let cover = match tile {
            Some(Tile::Ready(image) | Tile::Placeholder(image)) => {
                img(image).size_full().object_fit(ObjectFit::Cover).into_any_element()
            }
            Some(Tile::Pending) => div().into_any_element(),
            Some(Tile::NoPreview) => screens::centred("No preview"),
            None => screens::centred("No pictures"),
        };
        let name = g.name.clone();
        let id = ElementId::from(SharedString::from(format!("home-card-{}-{j}", kind.id())));
        crate::qa::note(&id, Kind::Navigates, None);
        let body = Self::card_box(id, g.title.clone(), side, cover, window, cx);
        body.on_hover(cx.listener(move |v, over: &bool, _, cx| {
            if v.reveal.hover(k, *over) {
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |_, _, _, cx| {
            if kind == ShelfKind::Continue {
                cx.emit(ContinueGallery(name.clone()));
            } else {
                cx.emit(OpenGallery(name.clone()));
            }
        }))
        .test_support()
        .into_any_element()
    }

    /// A card's frame: the picture area (`cover`, the hover ring over it) and the title under it.
    fn card_box(
        id: ElementId,
        title: impl Into<SharedString>,
        side: f32,
        cover: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::base::ObservedElement<gpui_kit::Stateful<gpui_kit::Div>> {
        let title: SharedString = title.into();
        // a Tab stop that Enter and Space press, with the focus ring, as a pressable row is
        let focus = chrome::keyed_focus(id.clone(), window, cx);
        let theme = cx.theme();
        let (ring, hover_ring) = (theme.ring, look::hover_ring(cx));
        let edge = crate::warmth::picture_edge(cx);
        div()
            .id(id)
            // observed before the focus binding, so tests can ask whether the card has the keyboard
            .test_support()
            .track_focus(&focus)
            .tab_index(0)
            .rounded(crate::warmth::COVER_RADIUS)
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .focus_visible(move |s| s.border_color(ring))
            .role(Role::Button)
            .aria_label(title.clone())
            .group("home-card")
            .w(px(side))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .cursor_pointer()
            .child(
                div()
                    .h(px((side * 0.69).round()))
                    .w_full()
                    .overflow_hidden()
                    .rounded(crate::warmth::COVER_RADIUS)
                    .relative()
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground)
                    .child(cover)
                    .child(
                        // over the picture, so it never moves the layout
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(crate::warmth::COVER_RADIUS)
                            .border_1()
                            // at rest the cover's faint edge, as on Galleries (`warmth::picture_edge`)
                            .border_color(edge)
                            .group_hover("home-card", move |s| s.border_color(hover_ring)),
                    ),
            )
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    // findable among the painted text: tests check a hidden title is drawn nowhere
                    .child(chrome::text(title)),
            )
    }

    /// The **Surprise me** card: `library.surprise`, as the menus run it.
    fn surprise_card(side: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = ElementId::from("home-surprise");
        crate::qa::note(&id, Kind::Navigates, Some("library.surprise"));
        let icon = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::Shuffle).size(rems(2.)))
            .into_any_element();
        Self::card_box(id, "Surprise me", side, icon, window, cx)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::Surprise), cx))
            .into_any_element()
    }

    /// A shelf's heading row: its title, and **Show all** where it has one.
    fn heading(kind: ShelfKind, cx: &Context<Self>) -> AnyElement {
        let show_all = kind.show_all().map(|query| {
            chrome::button(
                SharedString::from(format!("home-show-all-{}", kind.id())),
                Kind::Navigates,
            )
            .label("Show all")
            .ghost()
            .small()
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ShowAll(query))))
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(chrome::section_title(kind.title()))
            .children(show_all)
            .into_any_element()
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(problem) = &self.problem {
            return chrome::meta(format!("Home couldn't be read: {problem}"), cx);
        }
        if !self.loaded {
            return div().into_any_element();
        }
        if self.shelves.is_empty() {
            let go = chrome::button("home-go-galleries", Kind::Navigates)
                .label("Go to Galleries")
                .primary()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::GoGalleries), cx));
            return chrome::empty_state(
                IconName::Images,
                "Nothing here yet",
                "Galleries you add show here: where you left off, what's new and what you starred.",
                [go],
            );
        }
        let (cols, side) = self.row(cx);
        let per_shelf = cols.min(MAX_CARDS);
        // the covers drawn this frame, in the order drawn
        let wanted: Vec<(String, String)> = self
            .shelves
            .iter()
            .flat_map(|s| s.galleries.iter().take(per_shelf))
            .filter_map(|g| Some((g.name.clone(), g.cover.clone()?)))
            .collect();
        self.thumbs.update(cx, |t, cx| t.want(wanted, side, window, cx));
        let gap = look::current(cx).metrics().card_gap;
        let mut k = 0;
        let mut sections: Vec<AnyElement> = Vec::new();
        let kinds: Vec<(ShelfKind, usize)> = self
            .shelves
            .iter()
            .map(|s| (s.kind, s.galleries.len().min(per_shelf)))
            .collect();
        for (kind, n) in kinds {
            let cards: Vec<AnyElement> = (0..n)
                .map(|j| {
                    k += 1;
                    self.card((kind, j, k - 1), side, window, cx)
                })
                .collect();
            sections.push(
                div()
                    .id(SharedString::from(format!("home-shelf-{}", kind.id())))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Self::heading(kind, cx))
                    .child(div().flex().gap(gap).children(cards))
                    .test_support()
                    .into_any_element(),
            );
        }
        sections.push(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(chrome::section_title("Surprise me"))
                .child(Self::surprise_card(side, window, cx))
                .into_any_element(),
        );
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap_6()
            .child(Self::width_watch(cx.entity().downgrade()))
            .children(sections)
            .into_any_element()
    }
}

impl Render for HomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.body(window, cx);
        div()
            .id("home-screen")
            .flex()
            .flex_col()
            .size_full()
            .child(chrome::toolbar("Home", None, [], cx))
            .child(
                div()
                    .id("home-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(div().p_4().child(body)),
            )
            .child(pointer_watch(cx.entity().downgrade(), |v: &mut Self| &mut v.reveal))
            .test_support()
    }
}
