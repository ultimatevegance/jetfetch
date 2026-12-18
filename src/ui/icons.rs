//! JetFetch uses Phosphor on desktop and on the web. The checked-in subset
//! keeps native builds offline. Refresh it with `node scripts/sync_icons.mjs`.
macro_rules! icons {
    ($($name:ident => $file:literal),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub enum Icon { $($name),+ }

        impl Icon {
            pub fn path(self) -> &'static str {
                match self {
                    $(Self::$name => concat!("phosphor/", $file, ".svg")),+
                }
            }
        }

        pub(crate) fn load(path: &str) -> Option<&'static [u8]> {
            match path {
                $(concat!("phosphor/", $file, ".svg") => Some(include_bytes!(
                    concat!("../../assets/phosphor/", $file, ".svg")
                )),)+
                _ => None,
            }
        }
    };
}

// Duotone gives objects and navigation a second plane. Simple glyphs use
// bolder strokes to stay legible on 12–16 point controls at 1×.
icons! {
    Activity => "pulse-bold",
    ArrowDown => "arrow-down-bold",
    ArrowDownToLine => "download-simple-bold",
    ArrowDownWideNarrow => "sort-descending-bold",
    ArrowLeft => "arrow-left-bold",
    ArrowUp => "arrow-up-bold",
    ArrowUpRight => "arrow-up-right-bold",
    BookOpen => "book-open-text-duotone",
    Boxes => "share-network-duotone",
    History => "clock-counter-clockwise-duotone",
    Check => "check-bold",
    ChevronLeft => "caret-left-bold",
    ChevronRight => "caret-right-bold",
    CircleAlert => "warning-circle-duotone",
    CircleCheck => "check-circle-duotone",
    CirclePause => "pause-circle-duotone",
    CirclePlay => "play-circle-duotone",
    Clapperboard => "film-slate-duotone",
    Clipboard => "clipboard-duotone",
    ClipboardPaste => "clipboard-text-duotone",
    Clock => "clock-duotone",
    Ellipsis => "dots-three-bold",
    ExternalLink => "arrow-square-out-bold",
    File => "file-duotone",
    FileArchive => "archive-duotone",
    FileDown => "file-arrow-down-duotone",
    FileStack => "files-duotone",
    FileText => "file-text-duotone",
    FileUp => "file-arrow-up-duotone",
    Film => "film-strip-duotone",
    Folder => "folder-simple-duotone",
    FolderOpen => "folder-open-duotone",
    Gauge => "gauge-duotone",
    Image => "image-square-duotone",
    Info => "info-duotone",
    Layers => "stack-simple-duotone",
    LayoutDashboard => "squares-four-duotone",
    Link => "link-simple-bold",
    List => "list-bold",
    ListVideo => "playlist-duotone",
    Moon => "moon-duotone",
    Music => "music-notes-duotone",
    Package => "package-duotone",
    Pause => "pause-fill",
    Play => "play-fill",
    Plus => "plus-bold",
    RefreshCw => "arrows-clockwise-bold",
    RotateCw => "arrow-clockwise-bold",
    Rss => "rss-bold",
    Search => "magnifying-glass-duotone",
    Settings => "sliders-horizontal-duotone",
    Square => "square-duotone",
    SquareCheck => "check-square-fill",
    Sun => "sun-duotone",
    Trash => "trash-simple-duotone",
    TrendingUp => "chart-line-up-duotone",
    X => "x-bold",
}
