//! The window's icons: gpui-kit's default Lucide bundle plus the few extra icons Mezzotint names. Every window must
//! register `AppAssets`, or each icon (the checkbox tick among them) draws as blank space.

use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

icon_assets!(
    Extras,
    [
        Images,
        Download,
        KeyRound,
        Link,
        SlidersHorizontal,
        Repeat,
        Shuffle,
        Timer,
        Maximize2,
        ImageUpscale,
        Minimize2,
        Keyboard,
        ImageOff,
        SquareCheck,
        Circle,
        MonitorOff,
        Lock,
        CircleQuestionMark,
        Trash,
        Image,
        Undo,
        Redo,
        ExternalLink,
        Funnel,
        Bookmark,
        Ellipsis,
        ScanSearch,
        Blend,
        Tag,
        StickyNote,
        Pencil,
        Merge,
        Split,
        FolderPlus,
        FolderMinus,
        FolderOutput,
        Palette,
        ShieldCheck,
        LayoutGrid,
        RotateCcw,
        FlipHorizontal2,
        CirclePause,
        StepBack,
        StepForward,
        BookOpen,
        GripVertical,
        ScreenShareOff,
        Bell,
        List,
        Puzzle,
        Copy,
        Film,
        FolderInput,
        Menu,
        PanelLeftClose,
        PanelLeftOpen,
        Clock,
        File,
        Hourglass,
        SkipForward,
        ScrollText,
        House,
        ListChecks,
        CheckCheck,
        Flag
    ]
);

/// Every icon path the app draws, so a test catches an icon added without its SVG. gpui-kit's own components ask
/// for theirs too (the checkbox's tick, the key field's eye).
pub const USED: &[&str] = &[
    "icons/house.svg",
    "icons/list-checks.svg",
    "icons/check-check.svg",
    "icons/clock.svg",
    "icons/file.svg",
    "icons/hourglass.svg",
    "icons/skip-forward.svg",
    "icons/scroll-text.svg",
    "icons/triangle-alert.svg",
    "icons/heart.svg",
    "icons/check.svg",
    "icons/grip-vertical.svg",
    "icons/eye.svg",
    "icons/eye-off.svg",
    "icons/settings.svg",
    "icons/sun.svg",
    "icons/moon.svg",
    "icons/chevron-down.svg",
    "icons/images.svg",
    "icons/star.svg",
    "icons/download.svg",
    "icons/key-round.svg",
    "icons/folder-open.svg",
    "icons/circle-alert.svg",
    "icons/loader-circle.svg",
    "icons/info.svg",
    "icons/copy.svg",
    "icons/close.svg",
    "icons/search.svg",
    "icons/play.svg",
    "icons/square-check.svg",
    "icons/circle-check.svg",
    "icons/circle.svg",
    "icons/star-fill.svg",
    "icons/monitor-off.svg",
    "icons/lock.svg",
    "icons/chevron-left.svg",
    "icons/arrow-left.svg",
    "icons/arrow-right.svg",
    "icons/pause.svg",
    "icons/timer.svg",
    "icons/repeat.svg",
    "icons/shuffle.svg",
    "icons/maximize-2.svg",
    "icons/minimize-2.svg",
    "icons/image-off.svg",
    "icons/link.svg",
    "icons/copy.svg",
    "icons/inbox.svg",
    "icons/refresh-cw.svg",
    "icons/delete.svg",
    "icons/circle-question-mark.svg",
    "icons/trash.svg",
    "icons/image.svg",
    "icons/undo.svg",
    "icons/redo.svg",
    "icons/external-link.svg",
    "icons/funnel.svg",
    "icons/bookmark.svg",
    "icons/ellipsis.svg",
    "icons/scan-search.svg",
    "icons/blend.svg",
    "icons/folder.svg",
    "icons/plus.svg",
    "icons/pencil.svg",
    "icons/merge.svg",
    "icons/split.svg",
    "icons/folder-plus.svg",
    "icons/folder-minus.svg",
    "icons/folder-output.svg",
    "icons/layout-grid.svg",
    "icons/palette.svg",
    "icons/shield-check.svg",
    "icons/rotate-cw.svg",
    "icons/rotate-ccw.svg",
    "icons/flip-horizontal-2.svg",
    "icons/circle-pause.svg",
    "icons/step-back.svg",
    "icons/step-forward.svg",
    "icons/book-open.svg",
    "icons/bell.svg",
    "icons/list.svg",
    "icons/puzzle.svg",
    "icons/film.svg",
    "icons/folder-input.svg",
    "icons/menu.svg",
    "icons/panel-left-close.svg",
    "icons/panel-left-open.svg",
    "icons/flag.svg",
];

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Extras.load(path)? {
            Some(svg) => Ok(Some(svg)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = Extras.list(path)?;
        all.extend(Assets.list(path)?);
        all.sort();
        all.dedup();
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::{AppAssets, USED};
    use gpui_kit::AssetSource as _;

    #[test]
    fn app_assets_load_every_named_icon() {
        for path in USED
            .iter()
            .chain(&["icons/check.svg", "icons/images.svg", "icons/circle.svg"])
        {
            let svg = AppAssets.load(path).ok().flatten();
            assert!(svg.is_some_and(|s| s.starts_with(b"<svg")), "{path} doesn't load");
        }
        let listed = AppAssets.list("icons/").unwrap();
        assert!(listed.iter().any(|p| p == "icons/key-round.svg") && listed.iter().any(|p| p == "icons/star.svg"));
        assert!(listed.windows(2).all(|w| w[0] < w[1]), "listed once each");
    }
}
