use super::*;
use crate::update::{self, Release};

#[derive(Default)]
pub(super) enum Check {
    #[default]
    Idle,
    Checking,
    Done(Release),
    Failed,
}

impl Downloader {
    pub(super) fn about(&mut self, check: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.panel {
            None => self.show(Panel::About, window, cx),
            Some(Panel::Settings) if !self.submitting => {
                self.options.tab = SettingsTab::About;
                self.modal_focus.focus(window, cx);
                self.error = None;
                cx.notify();
            }
            Some(Panel::About) => (),
            _ => return,
        }
        if check {
            self.check_updates(cx);
        }
    }

    pub(super) fn check_updates(&mut self, cx: &mut Context<Self>) {
        if matches!(self.update, Check::Checking) {
            return;
        }
        self.update = Check::Checking;
        let proxy = self.library.settings.proxy.clone();
        let task = cx
            .background_executor()
            .spawn(async move { update::check(&proxy) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |app, cx| {
                app.update = match result {
                    Ok(release) => Check::Done(release),
                    Err(_) => Check::Failed,
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn about_form(&self, p: Palette, cx: &Context<Self>) -> Div {
        let (status, color) = match &self.update {
            Check::Idle => (t("update_hint").into(), p.dim),
            Check::Checking => (t("checking_updates").into(), p.blue),
            Check::Done(Release::Current) => (t("up_to_date").into(), p.green),
            Check::Done(Release::Ahead(version)) => {
                (format!("{} v{version}", t("no_newer_release")), p.dim)
            }
            Check::Done(Release::Available(version)) => {
                (format!("{} v{version}", t("update_available")), p.green)
            }
            Check::Failed => (t("update_error").into(), p.red),
        };
        let available = matches!(self.update, Check::Done(Release::Available(_)));
        let checking = matches!(self.update, Check::Checking);
        let action = if available {
            t("view_update")
        } else if matches!(self.update, Check::Failed) {
            t("retry")
        } else {
            t("check_updates")
        };
        let link = |id: &'static str, name: &'static str, url: &'static str| {
            clickable(id, name)
                .gap_1()
                .py_1()
                .child(text(name, 13., p.blue))
                .child(icon(Icon::ArrowUpRight, 14., p.blue))
                .on_click(move |_, _, cx| cx.open_url(url))
        };
        col()
            .gap_4()
            .child(
                row().gap_4().child(logo(72.)).child(
                    col()
                        .flex_1()
                        .gap_1()
                        .child(
                            row()
                                .gap_2()
                                .child(text("JetFetch", 24., p.ink).font_weight(FontWeight::BOLD))
                                .child(text(concat!("v", env!("CARGO_PKG_VERSION")), 14., p.muted)),
                        )
                        .child(text(t("about_description"), 13., p.dim)),
                ),
            )
            .child(
                row()
                    .bg(p.subtle)
                    .rounded(px(14.))
                    .p_3()
                    .gap_3()
                    .child(text(status, 13., color).min_w_0().flex_1())
                    .child(
                        pill("check-updates", action, p, true)
                            .child(icon(
                                if available {
                                    Icon::ExternalLink
                                } else {
                                    Icon::RefreshCw
                                },
                                15.,
                                rgb(0xffffff),
                            ))
                            .child(action)
                            .when(checking, |s| s.opacity(0.6))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if available {
                                    cx.open_url(update::RELEASES);
                                } else {
                                    app.check_updates(cx);
                                }
                            })),
                    ),
            )
            .child(
                row()
                    .gap_4()
                    .child(link(
                        "website",
                        t("website"),
                        "https://ultimatevegance.github.io/jetfetch/",
                    ))
                    .child(link(
                        "repository",
                        "GitHub",
                        "https://github.com/ultimatevegance/jetfetch",
                    ))
                    .child(spacer())
                    .child(link("releases", t("version_link"), update::RELEASES)),
            )
    }
}
