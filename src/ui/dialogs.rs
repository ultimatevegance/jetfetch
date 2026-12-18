use super::*;
use crate::i18n::Language;
use gpui_kit::base::FocusTrapElement;

pub(super) fn label(value: &'static str, p: Palette) -> Div {
    text(value, 13., p.dim).font_weight(FontWeight::MEDIUM)
}

pub(super) fn field(input: &Entity<InputState>, name: &'static str, p: Palette) -> Div {
    row()
        .px(px(12.))
        .h(px(39.))
        .rounded(px(11.))
        .bg(p.subtle)
        .child(
            Input::new(input)
                .appearance(false)
                .aria_label(name)
                .text_size(px(14.)),
        )
}

impl Downloader {
    pub(super) fn dialog(&self, p: Palette, short: bool, cx: &Context<Self>) -> Div {
        let Some(panel) = self.panel else {
            return div();
        };
        let title = match panel {
            Panel::New => t("new"),
            Panel::Settings => t("settings"),
            Panel::About => t("about_title"),
            Panel::Details(_) => t("details"),
            Panel::ClearHistory => t("history_confirm"),
            Panel::RemoveSelected => t("remove_selected"),
            Panel::Schedule | Panel::ScheduleMedia => t("schedule"),
            Panel::Remove(id) => {
                if self
                    .library
                    .tasks
                    .iter()
                    .any(|item| item.id == id && item.status == Status::Complete)
                {
                    t("remove_history")
                } else {
                    t("remove_task")
                }
            }
        };
        let mut body = col().gap(px(16.));
        let mut footer = row().gap(px(9.));
        let mut confirm = None;
        match panel {
            Panel::About => {
                body = body.child(self.about_form(p, cx));
            }
            Panel::New => {
                body = body.child(self.new_form(p, short, cx));
                confirm = Some(if self.torrent_request.is_some() {
                    t("loading")
                } else if self.start == Start::Paused {
                    t("enqueue")
                } else if self.start == Start::Scheduled {
                    t("schedule")
                } else {
                    t("start")
                });
            }
            Panel::Settings => {
                body = body.child(self.settings_form(p, short, cx));
                confirm = Some(t("save"));
            }
            Panel::Schedule | Panel::ScheduleMedia => {
                if panel == Panel::Schedule {
                    body = body.child(text(
                        format!("{} · {}", t("eligible_tasks"), self.targets.len()),
                        14.,
                        p.dim,
                    ));
                }
                body = body.child(self.start_options(p, cx));
                confirm = Some(if self.start == Start::Now {
                    t("start_now")
                } else {
                    t("schedule")
                });
            }
            Panel::RemoveSelected => {
                body = body
                    .child(
                        text(
                            format!("{} · {}", t("selected_tasks"), self.targets.len()),
                            15.,
                            p.ink,
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(text(t("remove_selected_hint"), 14., p.dim));
                confirm = Some(t("remove"));
            }
            Panel::ClearHistory => {
                body = body
                    .child(
                        text(
                            format!("{} · {}", t("history_total"), self.history.clear.len()),
                            15.,
                            p.ink,
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(text(t("history_keep"), 14., p.dim));
                confirm = Some(t("history_clear"));
            }
            Panel::Details(id) | Panel::Remove(id) => {
                if let Some(task) = self.library.tasks.iter().find(|item| item.id == id) {
                    if panel == Panel::Remove(id) {
                        body = body
                            .child(text(task.name.clone(), 15., p.ink).truncate())
                            .child(text(
                                if task.seeding() {
                                    t("remove_seed")
                                } else if task.status == Status::Complete {
                                    t("keep_file")
                                } else {
                                    t("lose_part")
                                },
                                14.,
                                p.dim,
                            ));
                        confirm = Some(t("remove"));
                    } else {
                        let pair = |label: &'static str, value: String| {
                            row()
                                .gap_4()
                                .child(text(label, 13., p.muted).w(px(91.)).flex_shrink_0())
                                .child(text(value, 13., p.ink).flex_1().truncate())
                        };
                        body = body
                            .child(
                                text(task.name.clone(), 17., p.ink)
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate(),
                            )
                            .child(pair(t("status"), task.state_label().to_string()))
                            .when(task.can_schedule(), |s| {
                                s.child(
                                    row()
                                        .gap_4()
                                        .child(
                                            text(t("start_time"), 13., p.muted)
                                                .w(px(91.))
                                                .flex_shrink_0(),
                                        )
                                        .when_some(task.timing_label(), |s, value| {
                                            s.child(text(value, 13., p.ink).truncate())
                                        })
                                        .child(
                                            clickable("edit-schedule", t("schedule"))
                                                .gap_1()
                                                .child(icon(Icon::Clock, 14., p.blue))
                                                .child(text(t("schedule"), 13., p.blue))
                                                .on_click(cx.listener(move |app, _, w, cx| {
                                                    app.schedule_one(id, w, cx)
                                                })),
                                        ),
                                )
                            })
                            .child(pair(t("source"), task.host()))
                            .child(pair(
                                t("history_created"),
                                crate::history::display_time(task.created),
                            ))
                            .when_some(task.finished, |s, at| {
                                s.child(pair(
                                    t("history_finished"),
                                    crate::history::display_time(at),
                                ))
                            })
                            .when_some(task.video, |s, q| {
                                s.child(pair(
                                    t("video_name"),
                                    format!("{} · {}", q.label(), q.extension().to_uppercase()),
                                ))
                            })
                            .when_some(task.captions.clone(), |s, code| {
                                s.child(pair(t("subtitles"), code))
                            })
                            .when(task.video.is_none(), |s| {
                                s.child(pair(t("sources"), (task.mirrors.len() + 1).to_string()))
                                    .when(task.status == Status::Active, |s| {
                                        s.child(pair(
                                            t("connections"),
                                            task.connections.to_string(),
                                        ))
                                    })
                            })
                            .child(pair(
                                t("progress"),
                                format!(
                                    "{} / {}  ·  {:.1}%",
                                    bytes(task.done),
                                    bytes(task.total),
                                    task.fraction() * 100.
                                ),
                            ))
                            .child(pair(t("folder"), task.directory.display().to_string()))
                            .when_some(task.sha256.clone(), |s, checksum| {
                                s.child(pair("SHA-256", checksum))
                            })
                            .when_some(task.error.clone(), |s, msg| s.child(text(msg, 13., p.red)));
                        let url = task.url.clone();
                        footer = footer
                            .child(
                                pill("remove", t("remove"), p, false)
                                    .bg(p.red.alpha(0.1))
                                    .text_color(p.red)
                                    .child(t("remove"))
                                    .on_click(cx.listener(move |app, _, w, cx| {
                                        app.show(Panel::Remove(id), w, cx)
                                    })),
                            )
                            .child(spacer())
                            .when(task.status == Status::Complete, |s| {
                                s.child(
                                    pill("again", t("history_restore"), p, false)
                                        .child(t("history_restore"))
                                        .on_click(
                                            cx.listener(move |app, _, w, cx| app.again(id, w, cx)),
                                        ),
                                )
                            })
                            .when(task.status == Status::Queued, |s| {
                                s.child(
                                    pill("priority", t("priority"), p, false)
                                        .child(t("priority"))
                                        .on_click(cx.listener(move |app, _, w, cx| {
                                            app.send(Command::Prioritize(id), cx);
                                            app.close(w, cx);
                                        })),
                                )
                            })
                            .child(
                                pill("copy", t("copy_url"), p, true)
                                    .child(t("copy_url"))
                                    .on_click(cx.listener(move |app, _, w, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            url.clone(),
                                        ));
                                        app.close(w, cx);
                                        app.message(t("copied"), cx);
                                    })),
                            );
                    }
                }
            }
        }
        if let Some(action) = confirm {
            footer = footer
                .child(spacer())
                .child(
                    pill("cancel", t("cancel"), p, false)
                        .child(t("cancel"))
                        .on_click(cx.listener(|app, _, w, cx| app.close(w, cx))),
                )
                .child(
                    if matches!(
                        panel,
                        Panel::Remove(_) | Panel::RemoveSelected | Panel::ClearHistory
                    ) {
                        danger_pill("confirm", action)
                    } else {
                        pill("confirm", action, p, true)
                    }
                    .child(action)
                    .when(self.submitting || self.torrent_request.is_some(), |s| {
                        s.opacity(0.5)
                    })
                    .on_click(cx.listener(|app, _, w, cx| app.confirm(w, cx))),
                );
        }
        let dialog = col()
            .w(px(554.))
            .px(px(25.))
            .py(px(if short { 16. } else { 25. }))
            .rounded(px(23.))
            .bg(p.dialog)
            .border_1()
            .border_color(p.edge)
            .shadow_2xl()
            .gap(px(if short { 12. } else { 18. }))
            .max_h(relative(0.94))
            .child(
                row()
                    .child(text(title, 21., p.ink).font_weight(FontWeight::SEMIBOLD))
                    .child(spacer())
                    .child(
                        tool("close", t("close"), Icon::X, p)
                            .on_click(cx.listener(|app, _, w, cx| app.close(w, cx))),
                    ),
            )
            .child(body.id("form").min_h_0().overflow_y_scroll())
            .when_some(self.error.clone(), |s, error| {
                s.child(text(error, 13., p.red))
            })
            .when(panel != Panel::About, |s| s.child(footer))
            .focus_trap("dialog", &self.modal_focus);
        center()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x080e216b))
            .child(dialog)
    }

    fn folder_picker(&self, path: &std::path::Path, p: Palette, cx: &Context<Self>) -> Div {
        col().gap_2().child(label(t("folder"), p)).child(
            clickable("change-folder", t("choose_folder"))
                .w_full()
                .h(px(41.))
                .px_3()
                .gap_2()
                .bg(p.subtle)
                .rounded(px(11.))
                .hover(move |s| s.bg(p.hover))
                .child(icon(Icon::Folder, 17., p.blue))
                .child(
                    text(path.display().to_string(), 13., p.dim)
                        .truncate()
                        .flex_1(),
                )
                .child(icon(Icon::ChevronRight, 15., p.muted))
                .on_click(cx.listener(|app, _, _, cx| app.choose_directory(cx))),
        )
    }

    fn new_form(&self, p: Palette, short: bool, cx: &Context<Self>) -> Div {
        let torrent = self.torrent_input(cx);
        let web = crate::feeds::torrent_url(&self.links.read(cx).value());
        if self.torrent_request.is_some() {
            return center()
                .h(px(110.))
                .gap_2()
                .child(icon(Icon::Boxes, 19., p.blue))
                .child(text(t("bt_meta"), 14., p.dim));
        }
        let source = if let Some(meta) = &self.torrent {
            self.torrent_form(meta, p, short, cx)
        } else {
            col()
                .gap(px(if short { 9. } else { 15. }))
                .child(
                    col()
                        .gap_2()
                        .child(
                            row()
                                .child(label(t("links"), p))
                                .child(spacer())
                                .when_some(web, |s, url| {
                                    s.child(
                                        clickable("preview-torrent", t("review_torrent"))
                                            .mr_4()
                                            .gap_1()
                                            .child(icon(Icon::FileStack, 14., p.blue))
                                            .child(text(t("review_torrent"), 13., p.blue))
                                            .on_click(cx.listener(move |app, _, w, cx| {
                                                let url = url.clone();
                                                let proxy = app.library.settings.proxy.clone();
                                                app.review_torrent(
                                                    move || {
                                                        crate::feeds::torrent(
                                                            url.as_str(),
                                                            &proxy,
                                                            None,
                                                        )
                                                    },
                                                    w,
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                                .child(
                                    clickable("torrent", t("bt_open"))
                                        .mr_4()
                                        .gap_1()
                                        .child(icon(Icon::FileUp, 14., p.blue))
                                        .child(text(t("bt_open"), 13., p.blue))
                                        .on_click(
                                            cx.listener(|app, _, w, cx| app.choose_torrent(w, cx)),
                                        ),
                                )
                                .child(
                                    clickable("paste", t("paste"))
                                        .gap_1()
                                        .child(icon(Icon::Clipboard, 14., p.blue))
                                        .child(text(t("paste"), 13., p.blue))
                                        .on_click(cx.listener(|app, _, w, cx| app.paste(w, cx))),
                                ),
                        )
                        .child(
                            div().bg(p.subtle).rounded(px(13.)).p_3().child(
                                Textarea::new(&self.links)
                                    .aria_label(t("links"))
                                    .appearance(false)
                                    .h(px(if short && self.start == Start::Scheduled {
                                        44.
                                    } else {
                                        89.
                                    }))
                                    .text_size(px(14.)),
                            ),
                        ),
                )
                .when(!torrent, |s| {
                    s.child(
                        row()
                            .gap(px(14.))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .child(label(t("filename"), p))
                                    .child(field(&self.filename, t("filename"), p)),
                            )
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .child(label("SHA-256", p))
                                    .child(field(&self.checksum, "SHA-256", p)),
                            ),
                    )
                })
        };
        col()
            .gap(px(if short { 9. } else { 13. }))
            .child(source)
            .child(self.folder_picker(&self.destination, p, cx))
            .when(torrent, |s| {
                let enabled = self.library.settings.seeding.enabled();
                s.child(text(
                    if enabled {
                        t("seed_warning")
                    } else {
                        t("bt_hint")
                    },
                    12.,
                    if enabled { p.orange } else { p.muted },
                ))
            })
            .when(!torrent, |s| {
                s.child(
                    row().child(
                        clickable("mirrors", t("mirrors"))
                            .gap_2()
                            .child(icon(
                                if self.mirrors {
                                    Icon::SquareCheck
                                } else {
                                    Icon::Square
                                },
                                17.,
                                if self.mirrors { p.blue } else { p.muted },
                            ))
                            .child(text(t("mirrors"), 13., p.dim))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.mirrors = !app.mirrors;
                                cx.notify();
                            })),
                    ),
                )
            })
            .child(self.start_options(p, cx))
    }

    pub(super) fn general_form(&self, p: Palette, cx: &Context<Self>) -> Div {
        let mut langs = segments(p);
        for (i, (language, name)) in [
            (Language::System, "system"),
            (Language::English, "english"),
            (Language::Simplified, "simplified"),
            (Language::Traditional, "traditional"),
        ]
        .into_iter()
        .enumerate()
        {
            langs = langs.child(
                segment(("lang", i), t(name), self.draft.language == language, p).on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.draft.language = language;
                        cx.notify();
                    }),
                ),
            );
        }
        let mut appearance = segments(p);
        for dark in [false, true] {
            appearance = appearance.child(
                segment(
                    ("mode", dark as usize),
                    if dark { t("dark") } else { t("light") },
                    self.draft.dark == dark,
                    p,
                )
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.draft.dark = dark;
                    app.appearance(&app.draft, window, cx);
                    cx.notify();
                })),
            );
        }
        let mut glass = segments(p);
        for n in [0_u8, 15, 28, 40, 50] {
            let label = if n == 0 {
                t("solid").to_string()
            } else {
                format!("{n}%")
            };
            glass = glass.child(
                segment(("glass", n as usize), label, self.draft.glass == n, p).on_click(
                    cx.listener(move |app, _, window, cx| {
                        app.draft.glass = n;
                        window.set_background_appearance(backdrop(&app.draft));
                        cx.notify();
                    }),
                ),
            );
        }
        let setting = |name, control: Div| {
            row()
                .flex_shrink_0()
                .justify_between()
                .child(label(name, p))
                .child(control)
        };
        col()
            .gap(px(13.))
            .child(setting(t("language"), langs))
            .child(setting(t("appearance"), appearance))
            .child(setting(t("glass"), glass))
            .child(div().h(px(1.)).bg(p.line))
            .child(self.folder_picker(&self.draft.directory, p, cx))
            .child(
                row()
                    .gap_2()
                    .child(label("Chrome", p))
                    .child(spacer())
                    .child(
                        clickable("chrome-help", t("chrome_get"))
                            .gap_1()
                            .child(text(t("chrome_get"), 12., p.blue))
                            .child(icon(Icon::ExternalLink, 13., p.blue))
                            .on_click(|_, _, cx| {
                                cx.open_url("https://github.com/ultimatevegance/jetfetch#chrome")
                            }),
                    )
                    .child(
                        segment("chrome-host", t("chrome_connect"), true, p).on_click(cx.listener(
                            |app, _, _, cx| {
                                app.connect_chrome(cx);
                            },
                        )),
                    ),
            )
    }
}
