//! The ways back that belong to no screen of their own: a tag renamed or deleted everywhere (Settings › Browsing), a
//! gallery's cover and picture order back to the automatic ones, the downloaded models removed, and the memory of
//! pictures saved before cleared (Settings › Downloads).

use crate::app::MezzotintApp;
use crate::chrome::{self, boxed_list, list_row, meta, section_title};
use crate::showme::anchor;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, TestSupportExt as _, WeakEntity, Window, div, rems,
};
use mezzotint_core::edits::Edit;
use mezzotint_core::looks::{faces, model};
use mezzotint_core::organise::clean_tag;

/// What a gallery goes back to the automatic one of (`gallery.auto_cover`, `gallery.reset_order`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Automatic {
    Cover,
    Order,
}

/// A gallery's grid asking for it.
pub struct AutomaticAsk(pub Automatic, pub String);

impl MezzotintApp {
    /// Tag `from` renamed to `to`, or deleted (`None`), on every gallery and picture: one edit, so one undo. A tag
    /// nothing shown has changes nothing, and the toast says so.
    pub fn retag(&mut self, from: &str, to: Option<&str>, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        let Some(tag) = clean_tag(from) else {
            return self.show_toast("Type the tag first".into(), false, cx);
        };
        let to = to.map(clean_tag);
        if to == Some(None) {
            return self.show_toast("Type the tag's new name first".into(), false, cx);
        }
        let to = to.flatten();
        let label = match &to {
            Some(to) => format!("Renamed the tag {tag} to {to}"),
            None => format!("Deleted the tag {tag}"),
        };
        let generation = self.generation();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let asked = tag.clone();
            let got = cx
                .background_spawn(async move {
                    if !lib.all_tags()?.iter().any(|(t, _)| *t == asked) {
                        return Ok(None);
                    }
                    match &to {
                        Some(to) => lib.rename_tag_edit(&asked, to),
                        None => lib.delete_tag_edit(&asked),
                    }
                    .map(Some)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.generation() != generation {
                    return;
                }
                match got {
                    Ok(Some(Edit::Batch(parts))) if parts.is_empty() => {}
                    Ok(Some(edit)) => app.apply_edit_as(label, edit, cx),
                    Ok(None) => app.show_toast(format!("No gallery or picture has the tag {tag}"), false, cx),
                    Err(e) => app.show_toast(crate::screens::problem_text(&e), false, cx),
                }
            });
        })
        .detach();
    }

    /// **Use the automatic cover** and **Reset the picture order**: an edit, or a word when there is nothing to reset.
    pub fn back_to_automatic(&mut self, what: Automatic, gallery: String, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        let generation = self.generation();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let g = gallery.clone();
            let set = cx
                .background_spawn(async move {
                    match what {
                        Automatic::Cover => lib.pinned_cover(&g).map(|c| c.is_some()),
                        Automatic::Order => lib.has_order(&g),
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.generation() != generation {
                    return;
                }
                match (set, what) {
                    (Ok(true), Automatic::Cover) => app.apply_edit(Edit::Cover(gallery, None), cx),
                    (Ok(true), Automatic::Order) => app.apply_edit(Edit::Order(gallery, Vec::new()), cx),
                    (Ok(false), Automatic::Cover) => {
                        app.show_toast("This gallery's cover is the automatic one".into(), false, cx);
                    }
                    (Ok(false), Automatic::Order) => {
                        app.show_toast("This gallery's pictures aren't arranged by hand".into(), false, cx);
                    }
                    (Err(e), _) => app.show_toast(crate::screens::problem_text(&e), false, cx),
                }
            });
        })
        .detach();
    }

    /// **Remove the model** (Search by look): its files go, and the search works by colours and likeness again.
    pub fn remove_look_model(&mut self, cx: &mut Context<Self>) {
        let Some(own) = self.library.as_ref().map(|l| l.paths().own_dir.join(model::DIR)) else {
            return;
        };
        Self::remove_model(own, model::files(), Self::start_looks, cx);
    }

    /// **Remove the models** (Blur faces): the pass stops; faces found stay blurred, and a picture not looked at yet
    /// stays hidden whole until they are downloaded again.
    pub fn remove_face_models(&mut self, cx: &mut Context<Self>) {
        let Some(own) = self.library.as_ref().map(|l| l.paths().own_dir.join(faces::DIR)) else {
            return;
        };
        self.stop_face_pass();
        Self::remove_model(own, faces::FILES, |_, cx| cx.notify(), cx);
    }

    fn remove_model(
        dir: std::path::PathBuf,
        files: &'static [model::ModelFile],
        then: fn(&mut Self, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx
                .background_spawn(async move { model::remove_files(&dir, files) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = done {
                    let why = crate::screens::problem_text(&e.into());
                    app.show_toast(format!("Couldn't remove it: {why}"), false, cx);
                }
                then(app, cx);
            });
        })
        .detach();
    }

    fn forget_fetched(&mut self, cx: &mut Context<Self>) {
        let Some(dl) = self.downloads.clone() else { return };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx.background_spawn(async move { dl.clear_archive() }).await;
            let _ = this.update(cx, |app, cx| {
                let said = match done {
                    Ok(()) => "Forgot the pictures saved before".to_string(),
                    Err(e) => crate::screens::problem_text(&e),
                };
                app.show_toast(said, false, cx);
            });
        })
        .detach();
    }
}

/// The two fields of **Rename or delete a tag**.
struct TagFields {
    from: Entity<InputState>,
    to: Entity<InputState>,
}

/// Settings › Browsing's **Rename or delete a tag**.
pub fn tags_section(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    app.library.as_ref()?;
    let state = window.use_keyed_state("tag-fields", cx, |window, cx| TagFields {
        from: cx.new(|cx| InputState::new(window, cx).placeholder("Tag")),
        to: cx.new(|cx| InputState::new(window, cx).placeholder("New name")),
    });
    let (from, to) = (state.read(cx).from.clone(), state.read(cx).to.clone());
    let field = |id: &'static str, input: &Entity<InputState>| {
        div()
            .id(id)
            .test_support()
            .w(rems(12.))
            .child(Input::new(input).small())
    };
    let (f, t) = (from.clone(), to.clone());
    let rename = chrome::button("tag-rename-all", crate::qa::Kind::Button)
        .label("Rename")
        .outline()
        .small()
        .on_click(cx.listener(move |app, _, _, cx| {
            let (from, to) = (f.read(cx).value().to_string(), t.read(cx).value().to_string());
            app.retag(&from, Some(&to), cx);
        }));
    let f = from.clone();
    let delete = chrome::button("tag-delete-all", crate::qa::Kind::Button)
        .label("Delete")
        .outline()
        .small()
        .on_click(cx.listener(move |app, _, _, cx| {
            let from = f.read(cx).value().to_string();
            app.retag(&from, None, cx);
        }));
    let row = list_row("tag-everywhere", cx)
        .flex_wrap()
        .gap_2()
        .child(field("tag-from", &from))
        .child(field("tag-to", &to))
        .child(rename)
        .child(delete)
        .into_any_element();
    Some(
        anchor(
            "tag-everywhere",
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_title("Rename or delete a tag"))
                .child(boxed_list(None, vec![row], cx))
                .child(meta(
                    "On every gallery and picture, and in its tag group. Smart folders and rules that name the tag \
                     aren't changed.",
                    cx,
                )),
        )
        .into_any_element(),
    )
}

/// Settings › Downloads' **Pictures saved before**: the download archive forgotten, asked in its row first.
pub fn fetched_section(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    app.downloads.as_ref()?;
    let asking = window.use_keyed_state("fetched-asking", cx, |_, _| false);
    let label = if *asking.read(cx) {
        "Forget every picture saved before?"
    } else {
        "Pictures saved before"
    };
    let row = list_row("row-fetched", cx).child(label.test_text(label));
    let row = if *asking.read(cx) {
        let (no, yes) = (asking.clone(), asking);
        row.child(
            div()
                .flex()
                .gap_2()
                .child(
                    chrome::button("fetched-cancel", crate::qa::Kind::Button)
                        .label("Cancel")
                        .outline()
                        .on_click(move |_, _, cx| {
                            no.update(cx, |a, cx| {
                                *a = false;
                                cx.notify();
                            });
                        }),
                )
                .child(
                    chrome::button("fetched-confirm", crate::qa::Kind::Button)
                        .label("Forget")
                        .danger()
                        .on_click(cx.listener(move |app, _, _, cx| {
                            yes.update(cx, |a, _| *a = false);
                            app.forget_fetched(cx);
                            cx.notify();
                        })),
                ),
        )
    } else {
        row.child(
            chrome::button("fetched-forget", crate::qa::Kind::Button)
                .label("Forget")
                .outline()
                .disabled(app.library.is_none())
                .on_click(move |_, _, cx| {
                    asking.update(cx, |a, cx| {
                        *a = true;
                        cx.notify();
                    });
                }),
        )
    };
    Some(
        anchor(
            "pictures-saved-before",
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_title("Deleted pictures"))
                .child(boxed_list(None, vec![row.into_any_element()], cx))
                .child(meta(
                    "Mezzotint remembers every picture it saved, so one you deleted isn't downloaded again. Forget \
                     clears that: a later download or check can bring deleted pictures back. This can't be undone.",
                    cx,
                )),
        )
        .into_any_element(),
    )
}
