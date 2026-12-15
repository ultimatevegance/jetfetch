//! A damaged library must never be replaced by a new, empty one on launch.
use super::*;

struct Problem {
    root: PathBuf,
    locked: bool,
}

impl Render for Problem {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(&Settings::default());
        let file = self.root.join("library.json");
        let path = if file.exists() {
            file
        } else {
            self.root.clone()
        };
        col()
            .size_full()
            .bg(p.dialog)
            .p(px(28.))
            .gap(px(17.))
            .child(
                row()
                    .gap_3()
                    .child(img("mark.svg").size(px(35.)))
                    .child(text(t("profile_read"), 19., p.ink).font_weight(FontWeight::SEMIBOLD)),
            )
            .child(text(
                if self.locked {
                    t("locked")
                } else {
                    t("profile_hint")
                },
                14.,
                p.dim,
            ))
            .child(spacer())
            .child(
                row()
                    .justify_end()
                    .gap_3()
                    .when(path.exists(), |s| {
                        s.child(
                            pill("locate", t("profile_locate"), p, false)
                                .child(t("profile_locate"))
                                .on_click(move |_, _, cx| cx.reveal_path(&path)),
                        )
                    })
                    .child(
                        pill("exit", t("quit"), p, true)
                            .child(t("quit"))
                            .on_click(|_, _, cx| cx.quit()),
                    ),
            )
    }
}

pub fn problem(root: PathBuf, error: anyhow::Error, cx: &mut App) {
    let locked = error.is::<std::fs::TryLockError>();
    crate::i18n::Language::System.activate();
    bind_keys(cx);
    apply(&Settings::default(), cx);
    let size = size(px(514.), px(246.));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size, cx))),
        window_min_size: Some(size),
        titlebar: Some(TitlebarOptions {
            title: Some("JetFetch".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, move |_, cx| {
        cx.new(|_| Problem { root, locked })
    })
    .detach_and_log_err(cx);
    cx.activate(true);
}
