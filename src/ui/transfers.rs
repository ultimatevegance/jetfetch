use super::*;
mod selection;
use std::{
    cell::{OnceCell, RefCell},
    rc::Rc,
};

struct Visible {
    filter: Filter,
    sort: Sort,
    query: String,
    rows: Rc<Vec<usize>>,
}

pub(super) struct TransferIndex {
    pub(super) active: Vec<usize>,
    #[cfg(any(target_os = "macos", windows))]
    pub(super) seeding: Vec<usize>,
    totals: [usize; 7],
    pub(super) counts: [usize; 5],
    fields: OnceCell<Vec<(String, String)>>,
    visible: RefCell<Option<Visible>>,
}
impl TransferIndex {
    pub fn new(tasks: &[Download]) -> Self {
        let mut totals = [0; 7];
        let mut counts = [0; 5];
        let mut active = Vec::new();
        #[cfg(any(target_os = "macos", windows))]
        let mut seeding = Vec::new();
        for (i, item) in tasks.iter().enumerate() {
            if item.status == Status::Active {
                active.push(i);
            }
            #[cfg(any(target_os = "macos", windows))]
            if item.seeding() {
                seeding.push(i);
            }
            counts[item.status as usize] += 1;
            totals[Category::of(&item.name) as usize] += 1;
        }
        Self {
            active,
            #[cfg(any(target_os = "macos", windows))]
            seeding,
            totals,
            counts,
            fields: OnceCell::new(),
            visible: RefCell::new(None),
        }
    }

    pub fn invalidate_sizes(&mut self) {
        self.visible.take();
    }

    // Only a query, a sort change, or a queue mutation invalidates the row
    // order. A network tick does not parse every URL in the library again.
    pub(super) fn visible(
        &self,
        tasks: &[Download],
        filter: Filter,
        sort: Sort,
        query: String,
    ) -> Rc<Vec<usize>> {
        if let Some(cached) = &*self.visible.borrow()
            && cached.filter == filter
            && cached.sort == sort
            && cached.query == query
        {
            return cached.rows.clone();
        }
        let fields = || {
            self.fields.get_or_init(|| {
                tasks
                    .iter()
                    .map(|d| (d.name.to_lowercase(), d.host().to_lowercase()))
                    .collect()
            })
        };
        let mut indices: Vec<_> = tasks
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(i, item)| {
                if !filter.matches(item) {
                    return None;
                }
                if !query.is_empty() {
                    let (name, host) = &fields()[i];
                    if !name.contains(&query) && !host.contains(&query) {
                        return None;
                    }
                }
                Some(i)
            })
            .collect();
        match sort {
            Sort::Recent if filter == Filter::History => {
                indices.sort_by_key(|&i| std::cmp::Reverse(tasks[i].history_time()))
            }
            Sort::Recent => indices.sort_by_key(|&i| std::cmp::Reverse(tasks[i].created)),
            Sort::Size => indices.sort_by_key(|&i| std::cmp::Reverse(tasks[i].total)),
            Sort::Name => indices.sort_by_key(|&i| &fields()[i].0),
        }
        let rows = Rc::new(indices);
        *self.visible.borrow_mut() = Some(Visible {
            filter,
            sort,
            query,
            rows: rows.clone(),
        });
        rows
    }
}

impl Downloader {
    pub(super) fn sidebar(&self, p: Palette, compact: bool, cx: &Context<Self>) -> Div {
        let totals = &self.index.totals;
        let counts = &self.index.counts;
        let item = |index: usize, filter: Filter, glyph: Icon, color: Rgba, n: usize| {
            let selected = filter == self.filter && self.inspected.is_none();
            let fg = if selected { p.blue } else { p.dim };
            let label = if compact && filter == Filter::All {
                t("compact_all")
            } else {
                filter.label()
            };
            clickable(("nav", index), filter.label())
                .w_full()
                .justify_start()
                .h(px(29.))
                .px(px(12.))
                .gap(px(if n >= 1000 { 5. } else { 9. }))
                .rounded(px(11.))
                .when(selected, |s| s.bg(p.tint))
                .when(!selected, |s| s.hover(move |s| s.bg(p.hover)))
                .child(icon(glyph, 19., if selected { p.blue } else { color }))
                .child(
                    text(label, 13.5, fg)
                        .min_w_0()
                        .truncate()
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        }),
                )
                .child(spacer())
                .when(n > 0, |s| {
                    s.child(text(
                        if n >= 10_000 {
                            format!("{}k", n / 1000)
                        } else {
                            n.to_string()
                        },
                        12.,
                        if selected { fg } else { p.muted },
                    ))
                })
                .on_click(cx.listener(move |app, _, w, cx| app.select(filter, w, cx)))
        };
        let section = |label| {
            text(label, 11., p.muted)
                .font_weight(FontWeight::SEMIBOLD)
                .ml(px(13.))
                .mt(px(11.))
                .mb(px(5.))
        };
        let mut nav = col()
            .id("nav-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(item(0, Filter::Dashboard, Icon::LayoutDashboard, p.dim, 0))
            .child(item(22, Filter::Media, Icon::Clapperboard, p.dim, 0))
            .child(item(25, Filter::Torrents, Icon::Search, p.dim, 0))
            .child(item(23, Filter::Feeds, Icon::Rss, p.dim, 0))
            .child(item(24, Filter::History, Icon::History, p.dim, 0))
            .child(section(t("library")))
            .child(item(
                1,
                Filter::All,
                Icon::Layers,
                p.dim,
                self.library.tasks.len(),
            ));
        for (i, (status, glyph)) in [
            (Status::Active, Icon::ArrowDownToLine),
            (Status::Queued, Icon::Clock),
            (Status::Paused, Icon::CirclePause),
            (Status::Complete, Icon::CircleCheck),
            (Status::Failed, Icon::CircleAlert),
        ]
        .into_iter()
        .enumerate()
        {
            nav = nav.child(item(
                i + 2,
                Filter::State(status),
                glyph,
                p.dim,
                counts[status as usize],
            ));
        }
        nav = nav.child(section(t("category")));
        for (index, category) in Category::ALL.into_iter().enumerate() {
            let (glyph, color) = p.category(category);
            nav = nav.child(item(
                index + 7,
                Filter::Type(category),
                glyph,
                color,
                totals[index],
            ));
        }
        col()
            .h_full()
            .w(px(if compact { 188. } else { 213. }))
            .px(px(13.))
            .flex_shrink_0()
            .border_r_1()
            .border_color(p.line)
            .child(
                drag_bar()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .h(px(if cfg!(target_os = "macos") { 95. } else { 70. }))
                    .when(cfg!(target_os = "macos"), |s| s.pt(px(31.)))
                    .px(px(10.))
                    .gap(px(10.))
                    .child(logo(36.))
                    .child(text("JetFetch", 21., p.ink).font_weight(FontWeight::BOLD)),
            )
            .child(nav)
            .child(
                row()
                    .h(px(62.))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(p.line)
                    .child(
                        clickable("preferences", t("settings"))
                            .h(px(36.))
                            .px(px(if compact { 6. } else { 12. }))
                            .gap(px(if compact { 6. } else { 10. }))
                            .rounded(px(10.))
                            .hover(move |s| s.bg(p.hover))
                            .child(icon(Icon::Settings, 19., p.dim))
                            .child(text(t("settings"), 14., p.dim))
                            .on_click(
                                cx.listener(|app, _, w, cx| app.show(Panel::Settings, w, cx)),
                            ),
                    )
                    .child(spacer())
                    .child(
                        tool("about", t("about_title"), Icon::Info, p)
                            .on_click(cx.listener(|app, _, w, cx| app.about(false, w, cx))),
                    )
                    .child(
                        tool(
                            "mode",
                            t("theme"),
                            if p.dark { Icon::Sun } else { Icon::Moon },
                            p,
                        )
                        .on_click(cx.listener(|app, _, _, cx| {
                            let mut settings = app.library.settings.clone();
                            settings.dark = !settings.dark;
                            app.send(Command::Configure(settings), cx);
                        })),
                    ),
            )
    }

    pub(super) fn content(
        &self,
        p: Palette,
        compact: bool,
        width: Pixels,
        cx: &Context<Self>,
    ) -> Div {
        if let Some(id) = self.inspected
            && let Some(task) = self
                .library
                .tasks
                .iter()
                .find(|d| d.id == id && d.peer.is_some())
        {
            return self.torrent_page(task, p, compact, cx);
        }
        if self.filter == Filter::Feeds {
            return self.feeds_page(p, compact, width, cx);
        }
        if self.filter == Filter::Torrents {
            return self.discovery_page(p, compact, cx);
        }
        if self.filter == Filter::Media {
            return self.media_page(p, compact, cx);
        }
        let pad = px(if compact { 18. } else { 28. });
        let dashboard = self.filter == Filter::Dashboard;
        let limit = self.library.settings.limit_kib;
        let path = self.library.settings.directory.clone();
        let path_label = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let shortcut = if cfg!(target_os = "macos") {
            "⌘ F"
        } else {
            "Ctrl F"
        };
        let header = row()
            .h(px(82.))
            .flex_shrink_0()
            .px(pad)
            .gap(px(14.))
            .child(
                drag_bar().flex_1().h_full().flex().items_center().child(
                    text(
                        if self.filter == Filter::History {
                            t("history_title")
                        } else {
                            self.filter.label()
                        },
                        if compact { 22. } else { 25. },
                        p.ink,
                    )
                    .font_weight(FontWeight::BOLD),
                ),
            )
            .child(
                row()
                    .w(px(if compact { 187. } else { 224. }))
                    .h(px(38.))
                    .px(px(12.))
                    .gap(px(8.))
                    .bg(p.subtle)
                    .rounded_full()
                    .child(icon(Icon::Search, 16., p.muted))
                    .child(
                        div().min_w_0().flex_1().child(
                            Input::new(&self.search)
                                .aria_label(t("search"))
                                .appearance(false)
                                .cleanable(true)
                                .text_size(px(13.)),
                        ),
                    )
                    .when(!compact && self.search.read(cx).value().is_empty(), |s| {
                        s.child(
                            text(shortcut, 11., p.muted)
                                .px(px(5.))
                                .rounded(px(5.))
                                .border_1()
                                .border_color(p.line),
                        )
                    }),
            )
            .child(
                pill("new", t("new"), p, true)
                    .child(icon(Icon::Plus, 18., rgb(0xffffff)))
                    .child(t("new"))
                    .on_click(cx.listener(|app, _, w, cx| app.show(Panel::New, w, cx))),
            );
        let footer = row()
            .px(pad)
            .gap_2()
            .h(px(42.))
            .flex_shrink_0()
            .when(self.offline.is_none(), |s| {
                s.child(dot(p.green, 7.))
                    .child(text(t("ready"), 12., p.muted))
            })
            .when(!dashboard, |s| {
                s.child(icon(Icon::ArrowDown, 14., p.blue)).child(text(
                    rate(self.speed()),
                    12.,
                    p.dim,
                ))
            })
            .child(spacer())
            .child(
                clickable("speed-limit", t("limit"))
                    .gap_1()
                    .child(icon(Icon::Gauge, 14., p.muted))
                    .child(text(
                        if limit > 0 {
                            rate(limit as u64 * 1024)
                        } else {
                            t("unlimited").to_string()
                        },
                        12.,
                        p.muted,
                    ))
                    .on_click(cx.listener(|app, _, w, cx| {
                        app.show(Panel::Settings, w, cx);
                        app.options.tab = SettingsTab::Network;
                    })),
            )
            .child(div().w(px(1.)).h(px(13.)).mx_2().bg(p.line))
            .child(
                clickable("folder", t("folder"))
                    .gap_2()
                    .max_w(px(200.))
                    .child(icon(Icon::FolderOpen, 15., p.muted))
                    .child(text(path_label, 12., p.muted).truncate())
                    .on_click(move |_, _, cx| cx.open_with_system(&path)),
            );
        col()
            .h_full()
            .flex_1()
            .min_w_0()
            .bg(p.main)
            .child(header)
            .when_some(self.offline.clone(), |s, error| {
                s.child(
                    row()
                        .mx(pad)
                        .mb_2()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(p.red.alpha(0.1))
                        .child(text(error, 13., p.red).flex_1().truncate())
                        .child(
                            clickable("retry", t("retry"))
                                .px_2()
                                .child(t("retry"))
                                .on_click(
                                    cx.listener(|app, _, _, cx| app.send(Command::Reconnect, cx)),
                                ),
                        ),
                )
            })
            .child(
                col()
                    .mx(pad)
                    .flex_1()
                    .min_h_0()
                    .when(dashboard, |s| s.child(self.dashboard(p, compact, cx)))
                    .when(self.filter == Filter::History, |s| {
                        s.child(self.history_page(p, compact, cx))
                    })
                    .when(!dashboard && self.filter != Filter::History, |s| {
                        s.child(self.transfers(p, compact, cx))
                    }),
            )
            .child(footer)
    }

    fn transfers(&self, p: Palette, compact: bool, cx: &Context<Self>) -> Div {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let tasks = &self.library.tasks;
        let no_search = query.is_empty();
        let indices = self.index.visible(tasks, self.filter, self.sort, query);
        if indices.is_empty() {
            let empty = tasks.is_empty() && no_search;
            return col()
                .flex_1()
                .items_center()
                .justify_center()
                .pb_8()
                .child(artwork(
                    if empty { Art::Inbox } else { Art::Search },
                    if compact { 208. } else { 248. },
                ))
                .child(
                    text(
                        if empty {
                            t("no_tasks")
                        } else {
                            t("no_results")
                        },
                        21.,
                        p.ink,
                    )
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .when(empty, |s| {
                    s.child(text(t("empty_hint"), 14., p.muted).mt_2())
                })
                .child(
                    pill(
                        "empty-action",
                        if empty {
                            t("from_clipboard")
                        } else {
                            t("clear_filter")
                        },
                        p,
                        false,
                    )
                    .mt_5()
                    .bg(p.tint)
                    .text_color(p.blue)
                    .child(icon(
                        if empty {
                            Icon::ClipboardPaste
                        } else {
                            Icon::List
                        },
                        16.,
                        p.blue,
                    ))
                    .child(if empty {
                        t("from_clipboard")
                    } else {
                        t("clear_filter")
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if empty {
                            app.show(Panel::New, w, cx);
                            app.paste(w, cx);
                        } else {
                            app.select(Filter::All, w, cx);
                        }
                    })),
                );
        }
        let view = cx.entity();
        let sort_label = match self.sort {
            Sort::Recent => t("recent"),
            Sort::Size => t("size_sort"),
            Sort::Name => t("alphabetical"),
        };
        let bulk = |label: &'static str, glyph: Icon, pause: bool| {
            selection::button(label, label, glyph, p.dim, p).on_click(cx.listener(
                move |app, _, _, cx| {
                    app.send(
                        if pause {
                            Command::Pause(None)
                        } else {
                            Command::Resume(None)
                        },
                        cx,
                    )
                },
            ))
        };
        let global = no_search && self.filter == Filter::All;
        let toolbar = if self.selecting {
            self.selection_bar(&indices, p, compact, cx)
        } else {
            row()
                .w_full()
                .child(
                    clickable("sort", t("sort"))
                        .px_2()
                        .gap_2()
                        .child(icon(Icon::ArrowDownWideNarrow, 16., p.muted))
                        .child(text(sort_label, 13., p.dim))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.sort = match app.sort {
                                Sort::Recent => Sort::Size,
                                Sort::Size => Sort::Name,
                                Sort::Name => Sort::Recent,
                            };
                            cx.notify();
                        })),
                )
                .child(text(format!("·  {}", indices.len()), 13., p.muted))
                .child(spacer())
                .when(
                    global
                        && self.index.counts[Status::Active as usize]
                            + self.index.counts[Status::Queued as usize]
                            > 0,
                    |s| s.child(bulk(t("pause_all"), Icon::Pause, true)),
                )
                .when(
                    global && self.index.counts[Status::Paused as usize] > 0,
                    |s| s.child(bulk(t("resume_all"), Icon::Play, false)),
                )
                .child(
                    selection::button(
                        "select-tasks",
                        t("select_tasks"),
                        Icon::SquareCheck,
                        p.blue,
                        p,
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.selected.clear();
                        app.selecting = true;
                        cx.notify();
                    })),
                )
        };
        card(p)
            .flex_1()
            .min_h_0()
            .child(
                toolbar
                    .h(px(54.))
                    .flex_shrink_0()
                    .px(px(if compact { 8. } else { 16. }))
                    .border_b_1()
                    .border_color(p.line),
            )
            .child(
                uniform_list("transfers", indices.len(), move |range, _, cx| {
                    view.update(cx, |app, cx| {
                        range
                            .map(|index| {
                                app.task_row(&app.library.tasks[indices[index]], p, compact, cx)
                            })
                            .collect()
                    })
                })
                .flex_1()
                .min_h_0(),
            )
    }

    pub(super) fn task_row(
        &self,
        task: &Download,
        p: Palette,
        compact: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = task.id;
        let selecting = self.selecting
            && matches!(
                self.filter,
                Filter::All | Filter::State(_) | Filter::Type(_)
            );
        let selected = selecting && self.selected.contains(&id);
        let seeding = task.seeding();
        let (glyph, color) = p.category(Category::of(&task.name));
        let status = task.status;
        let fg = p.status(status);
        let category_icon = center()
            .size(px(42.))
            .rounded(px(13.))
            .bg(color.alpha(0.14))
            .child(icon(glyph, 22., color));
        let percent = task.fraction();
        let size = if task.total == 0 || status == Status::Complete {
            bytes(task.done)
        } else {
            format!("{} / {}", bytes(task.done), bytes(task.total))
        };
        let eta = task
            .total
            .saturating_sub(task.done)
            .checked_div(task.speed)
            .filter(|v| *v > 0);
        let mut info = col().flex_1().min_w_0().gap(px(6.)).child(
            text(task.name.clone(), 14.5, p.ink)
                .font_weight(FontWeight::SEMIBOLD)
                .truncate(),
        );
        if status.pending() || status == Status::Paused {
            info = info.child(
                div()
                    .h(px(5.))
                    .rounded_full()
                    .bg(p.subtle)
                    .child(div().h_full().w(relative(percent)).rounded_full().bg(fg)),
            );
        }
        let detail = row()
            .min_w_0()
            .overflow_hidden()
            .gap(px(if compact { 8. } else { 12. }))
            .child(text(size, 12., p.muted).flex_shrink_0())
            .when(seeding, |s| {
                s.child(text(format!("↑ {}", rate(task.upload)), 12., p.green).flex_shrink_0())
            })
            .when_some(task.timing_label(), |s, timing| {
                s.child(text(timing, 12., p.muted).truncate())
            })
            .when(self.filter == Filter::History, |s| {
                let date = crate::history::display_time(task.history_time());
                let stamp = if task.finished.is_none() {
                    format!("{} {date}", t("history_created"))
                } else {
                    date
                };
                s.child(text(stamp, 12., p.muted).truncate())
            })
            .when(status == Status::Active, |s| {
                s.child(text(rate(task.speed), 12., p.blue))
                    .when_some(eta, |s, seconds| {
                        s.child(text(
                            format!(
                                "{:02}:{:02}:{:02}",
                                seconds / 3600,
                                (seconds / 60) % 60,
                                seconds % 60
                            ),
                            12.,
                            p.muted,
                        ))
                    })
            })
            .when(status == Status::Complete, |s| {
                s.child(text(task.host(), 12., p.muted).truncate())
            })
            .when_some(task.error.clone(), |s, error| {
                s.child(text(error, 12., p.red).truncate())
            });
        let (label, action) = match status {
            Status::Active | Status::Queued => (t("pause"), Icon::Pause),
            Status::Paused => (t("resume"), Icon::Play),
            Status::Failed => (t("retry"), Icon::RotateCw),
            Status::Complete if seeding => (t("stop_seeding"), Icon::Square),
            Status::Complete => (t("reveal"), Icon::FolderOpen),
        };
        let path = task.path();
        row()
            .id(format!("item-{id}"))
            .w_full()
            .h(px(90.))
            .px(px(if compact { 14. } else { 21. }))
            .gap(px(14.))
            .border_b_1()
            .border_color(p.line)
            .when(!selected, |s| s.hover(move |s| s.bg(p.subtle)))
            .when(selecting, |s| {
                s.role(Role::Button)
                    .aria_label(task.name.clone())
                    .aria_selected(selected)
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |s| s.border_1().border_color(p.blue))
                    .cursor_pointer()
                    .when(selected, |s| s.bg(p.tint))
                    .child(icon(
                        if selected {
                            Icon::SquareCheck
                        } else {
                            Icon::Square
                        },
                        19.,
                        if selected { p.blue } else { p.muted },
                    ))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.selecting && !app.selected.remove(&id) {
                            app.selected.insert(id);
                        }
                        cx.notify();
                    }))
            })
            .child(category_icon)
            .child(info.child(detail))
            .child(
                col()
                    .w(px(101.))
                    .items_end()
                    .gap_1()
                    .child(
                        text(task.state_label(), 12., fg)
                            .whitespace_nowrap()
                            .font_weight(FontWeight::MEDIUM)
                            .px(px(10.))
                            .py(px(3.))
                            .bg(fg.alpha(0.11))
                            .rounded_full(),
                    )
                    .when(task.total > 0 && status != Status::Complete, |s| {
                        s.child(text(format!("{:.1}%", percent * 100.), 12., p.muted))
                    }),
            )
            .when(!selecting, |s| {
                s.child(
                    row()
                        .gap(px(3.))
                        .child(tool(format!("action-{id}"), label, action, p).on_click(
                            cx.listener(move |app, _, _, cx| match status {
                                Status::Complete if seeding => {
                                    app.send(Command::StopSeeding(id), cx)
                                }
                                Status::Complete if path.exists() => cx.reveal_path(&path),
                                Status::Complete => app.message(t("missing_file"), cx),
                                Status::Active | Status::Queued => {
                                    app.send(Command::Pause(Some(id)), cx)
                                }
                                _ => app.send(Command::Resume(Some(id)), cx),
                            }),
                        ))
                        .child(
                            tool(format!("details-{id}"), t("details"), Icon::Ellipsis, p)
                                .on_click(cx.listener(move |app, _, w, cx| {
                                    app.show(Panel::Details(id), w, cx)
                                })),
                        ),
                )
            })
    }
}
