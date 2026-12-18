use super::*;
use crate::search::{self, Catalogs, Order, Results, Source};
use std::{collections::VecDeque, sync::Arc};

pub(super) struct Discovery {
    pub input: Entity<InputState>,
    pub(super) catalogs: Arc<Catalogs>,
    results: Results,
    generation: u64,
    list_id: usize,
    waiting: VecDeque<usize>,
    active: usize,
}

impl Discovery {
    pub fn new(settings: &Settings, window: &mut Window, cx: &mut Context<Downloader>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("torrent_query")));
        cx.subscribe(&input, |app, input, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. }
                if app.panel.is_none() && app.filter == Filter::Torrents =>
            {
                app.search_torrents(cx);
            }
            InputEvent::Change if input.read(cx).value().is_empty() => {
                app.discovery.clear();
                cx.notify();
            }
            _ => {}
        })
        .detach();
        Self {
            input,
            catalogs: Arc::new(Catalogs::new(settings.feeds.clone())),
            results: Results::default(),
            generation: 0,
            list_id: 0,
            waiting: VecDeque::new(),
            active: 0,
        }
    }

    fn clear(&mut self) {
        self.generation += 1;
        self.list_id += 1;
        self.waiting.clear();
        self.results = Results::default();
    }

    pub(super) fn set_resolution(&mut self, value: Option<crate::feeds::Resolution>) {
        self.results.set_resolution(value);
        self.list_id += 1;
    }

    pub fn reset(&mut self, old: &Settings, new: &Settings) {
        self.clear();
        if old.proxy != new.proxy {
            self.catalogs = Arc::new(Catalogs::new(new.feeds.clone()));
        } else if old.feeds != new.feeds {
            self.catalogs = Arc::new(self.catalogs.with_feeds(new.feeds.clone()));
        }
    }

    fn enqueue(&mut self, retry: bool) {
        for (i, group) in self.results.groups.iter_mut().enumerate() {
            if self.results.filter.is_none_or(|selected| selected == i)
                && group.next.is_some()
                && !group.pending
                && group.failed == retry
            {
                group.pending = true;
                group.failed = false;
                self.waiting.push_back(i);
            }
        }
    }
}

impl Downloader {
    pub(super) fn search_torrents(&mut self, cx: &mut Context<Self>) {
        let query = match search::query(&self.discovery.input.read(cx).value()) {
            Ok(query) => query,
            Err(error) => return self.message(error.to_string(), cx),
        };
        let sources = &self.library.settings.search_sources;
        if sources.is_empty() {
            return self.message(t("no_indexers"), cx);
        }
        let state = &mut self.discovery;
        if state.results.query == query && state.results.groups.iter().any(|g| g.pending) {
            return;
        }
        state.clear();
        state.results = Results::new(query, sources);
        state.enqueue(false);
        self.run_search(cx);
    }

    fn run_search(&mut self, cx: &mut Context<Self>) {
        // Retain the in-flight count across searches. Replacing a query drops
        // queued work immediately; stale responses can only release a slot.
        let state = &mut self.discovery;
        while state.active < 4
            && let Some(index) = state.waiting.pop_front()
        {
            let generation = state.generation;
            let source = self.library.settings.search_sources[index].clone();
            let proxy = self.library.settings.proxy.clone();
            let query = state.results.query.clone();
            let cursor = state.results.groups[index].next.unwrap_or_default();
            let catalogs = state.catalogs.clone();
            state.active += 1;
            let job = cx
                .background_executor()
                .spawn(async move { source.search(&query, cursor, &proxy, &catalogs) });
            cx.spawn(async move |view, cx| {
                let response = job.await;
                let _ = view.update(cx, |app, cx| {
                    let state = &mut app.discovery;
                    state.active -= 1;
                    if generation == state.generation {
                        state.results.finish(index, response);
                    }
                    app.run_search(cx);
                });
            })
            .detach();
        }
        cx.notify();
    }

    pub(super) fn discovery_page(&self, p: Palette, compact: bool, cx: &Context<Self>) -> Div {
        let state = &self.discovery;
        let results = &state.results;
        let initial = results.groups.is_empty();
        let sources = &self.library.settings.search_sources;
        let mut page = col()
            .h_full()
            .flex_1()
            .min_w_0()
            .px(px(if compact { 18. } else { 28. }))
            .bg(p.main)
            .child(
                row()
                    .h(px(74.))
                    .flex_shrink_0()
                    .gap_3()
                    .child(
                        drag_bar().h_full().flex_1().flex().items_center().child(
                            text(t("torrent_search"), if compact { 22. } else { 25. }, p.ink)
                                .font_weight(FontWeight::BOLD),
                        ),
                    )
                    .child(
                        pill("top-torrents", t("popular_torrents"), p, false)
                            .child(icon(Icon::TrendingUp, 16., p.blue))
                            .child(t("popular_torrents"))
                            .on_click(
                                cx.listener(|app, _, w, cx| app.browse_resources(true, w, cx)),
                            ),
                    )
                    .child(
                        tool("add-feed", t("subscribe"), Icon::Rss, p)
                            .tooltip(|w, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(t("subscribe"))
                                    .build(w, cx)
                            })
                            .on_click(
                                cx.listener(|app, _, w, cx| app.browse_resources(false, w, cx)),
                            ),
                    )
                    .child(
                        pill("indexers", t("torrent_sources"), p, false)
                            .child(icon(Icon::Settings, 17., p.blue))
                            .child(t("torrent_sources"))
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.show(Panel::Settings, w, cx);
                                app.options.tab = SettingsTab::Search;
                            })),
                    ),
            )
            .child(
                row()
                    .gap_3()
                    .flex_shrink_0()
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .px_4()
                            .h(px(44.))
                            .bg(p.subtle)
                            .rounded(px(14.))
                            .child(icon(Icon::Search, 18., p.muted))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&state.input)
                                        .aria_label(t("torrent_query"))
                                        .appearance(false)
                                        .cleanable(true)
                                        .text_size(px(15.)),
                                ),
                            ),
                    )
                    .when(results.has_video, |s| {
                        s.child(self.resolution_filter(results.resolution, p, cx))
                    })
                    .child(
                        pill("run-search", t("search_tab"), p, true)
                            .h(px(44.))
                            .px_6()
                            .rounded(px(14.))
                            .child(t("search_tab"))
                            .on_click(cx.listener(|app, _, _, cx| app.search_torrents(cx))),
                    ),
            );
        if initial {
            return page.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .px_5()
                    .child(artwork(Art::Search, if compact { 192. } else { 232. }))
                    .child(
                        text(
                            if sources.is_empty() {
                                t("no_indexers")
                            } else {
                                t("search_intro")
                            },
                            17.,
                            p.ink,
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        text(
                            sources
                                .iter()
                                .map(Source::label)
                                .collect::<Vec<_>>()
                                .join("  ·  "),
                            13.,
                            p.dim,
                        )
                        .max_w_full()
                        .truncate(),
                    )
                    .child(
                        text(t("source_privacy"), 13., p.muted)
                            .max_w(px(470.))
                            .text_center(),
                    ),
            );
        }
        let mut chips = row()
            .id("result-sources")
            .overflow_x_scroll()
            .gap_2()
            .min_w_0()
            .flex_1();
        let filter = |id: usize, label: String, index: Option<usize>, failed: bool| {
            let on = results.filter == index;
            clickable(("result-filter", id), label.clone())
                .px_3()
                .h(px(31.))
                .rounded(px(10.))
                .bg(if on { p.tint } else { p.subtle })
                .hover(move |s| s.bg(if on { p.tint } else { p.hover }))
                .child(
                    text(
                        label,
                        12.,
                        if failed {
                            p.red
                        } else if on {
                            p.blue
                        } else {
                            p.dim
                        },
                    )
                    .font_weight(FontWeight::MEDIUM)
                    .max_w(px(196.))
                    .truncate(),
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.discovery.results.filter(index);
                    app.discovery.list_id += 1;
                    cx.notify();
                }))
        };
        chips = chips.child(filter(
            0,
            format!("{}  {}", t("all_sources"), results.total),
            None,
            false,
        ));
        let mut waiting = false;
        let mut failed = false;
        let mut more = false;
        for (i, group) in results.groups.iter().enumerate() {
            let count = if group.failed {
                "!".to_owned()
            } else if group.pending {
                "…".to_owned()
            } else {
                group.matching.to_string()
            };
            chips = chips.child(filter(
                i + 1,
                format!("{}  {count}", group.label),
                Some(i),
                group.failed,
            ));
            if results.filter.is_none_or(|selected| selected == i) {
                waiting |= group.pending;
                failed |= group.failed;
                more |= group.next.is_some() && !group.failed;
            }
        }
        page = page.child(row().flex_shrink_0().h(px(62.)).child(chips));
        let number_width = if compact { 62. } else { 83. };
        let column = |id: &'static str, name: &'static str, order: Order, width: f32| {
            let on = results.order == order;
            let color = if on { p.blue } else { p.muted };
            clickable(id, name)
                .h(px(36.))
                .gap_1()
                .when(width > 0., |s| s.w(px(width)).justify_end())
                .when(width == 0., |s| s.flex_1().justify_start().min_w_0())
                .child(text(name, 12., color).font_weight(FontWeight::MEDIUM))
                .when(on && order != Order::Relevance, |s| {
                    s.child(icon(
                        if results.descending {
                            Icon::ArrowDown
                        } else {
                            Icon::ArrowUp
                        },
                        12.,
                        color,
                    ))
                })
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.discovery.results.sort(order);
                    app.discovery.list_id += 1;
                    cx.notify();
                }))
        };
        let button_width = if compact { 40. } else { 100. };
        let head = row()
            .px_4()
            .gap_2()
            .flex_shrink_0()
            .border_b_1()
            .border_color(p.line)
            .child(column(
                "relevance",
                t("search_relevance"),
                Order::Relevance,
                0.,
            ))
            .child(column("size", t("resource_size"), Order::Size, 86.))
            .child(column("seeds", t("seeds"), Order::Seeds, number_width))
            .child(column(
                "leeches",
                t("leechers"),
                Order::Leechers,
                number_width,
            ))
            .child(div().w(px(button_width)).flex_shrink_0());
        let view = cx.entity();
        let list = uniform_list(
            ("torrent-results", state.list_id),
            results.rows.len(),
            move |range, _, cx| {
                view.update(cx, |app, cx| {
                    let results = &app.discovery.results;
                    range
                        .filter_map(|row_index| {
                            let &(i, j) = results.rows.get(row_index)?;
                            let group = &results.groups[i];
                            let entry = group.entries[j].clone();
                            let id = i * search::MAX_RESULTS + j;
                            let subtitle = [group.label.as_str(), entry.kind.label(), &entry.date]
                                .into_iter()
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join("  ·  ");
                            let numeric = |value: Option<String>, width, color| {
                                text(value.unwrap_or_else(|| "—".into()), 13., color)
                                    .w(px(width))
                                    .text_right()
                                    .flex_shrink_0()
                                    .truncate()
                            };
                            Some(
                                row()
                                    .id(("torrent-row", id))
                                    .h(px(64.))
                                    .px_4()
                                    .gap_2()
                                    .w_full()
                                    .hover(move |s| s.bg(p.hover))
                                    .child(
                                        col()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                text(entry.title.clone(), 14., p.ink)
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .truncate(),
                                            )
                                            .child(text(subtitle, 12., p.muted).truncate()),
                                    )
                                    .child(numeric(entry.size.map(bytes), 86., p.dim))
                                    .child(numeric(
                                        entry.seeders.map(|n| n.to_string()),
                                        number_width,
                                        if entry.seeders.is_some_and(|n| n > 0) {
                                            p.green
                                        } else {
                                            p.muted
                                        },
                                    ))
                                    .child(numeric(
                                        entry.leechers.map(|n| n.to_string()),
                                        number_width,
                                        p.dim,
                                    ))
                                    .child(
                                        clickable(
                                            ("get-result", id),
                                            format!("{} · {}", t("start"), entry.title),
                                        )
                                        .w(px(button_width))
                                        .h(px(32.))
                                        .rounded(px(10.))
                                        .bg(p.tint)
                                        .gap_1()
                                        .hover(move |s| s.bg(p.blue.alpha(0.26)))
                                        .child(icon(Icon::ArrowDownToLine, 15., p.blue))
                                        .when(!compact, |s| s.child(text(t("start"), 13., p.blue)))
                                        .on_click(
                                            cx.listener(move |app, _, w, cx| {
                                                app.open_entry(&entry, w, cx)
                                            }),
                                        ),
                                    ),
                            )
                        })
                        .collect()
                })
            },
        )
        .flex_1()
        .min_h_0();
        let empty = if waiting {
            t("loading")
        } else if failed {
            t("feed_network")
        } else {
            t("empty_search")
        };
        let footer = row()
            .h(px(57.))
            .flex_shrink_0()
            .gap_3()
            .child(
                text(
                    format!("{}  ·  {}", results.query, results.rows.len()),
                    13.,
                    p.dim,
                )
                .flex_1()
                .min_w_0()
                .truncate(),
            )
            .when(failed, |s| {
                s.child(text(t("indexer_failed"), 12., p.orange)).child(
                    pill("retry-indexer", t("retry"), p, false)
                        .h(px(32.))
                        .child(t("retry"))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.discovery.enqueue(true);
                            app.run_search(cx);
                        })),
                )
            })
            .when(waiting, |s| s.child(text(t("loading"), 13., p.muted)))
            .when(!waiting && more, |s| {
                s.child(
                    pill("more-torrents", t("load_more"), p, false)
                        .h(px(32.))
                        .child(t("load_more"))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.discovery.enqueue(false);
                            app.run_search(cx);
                        })),
                )
            });
        page.child(
            card(p)
                .flex_1()
                .min_h_0()
                .child(head)
                .when(results.rows.is_empty(), |s| {
                    s.child(
                        center()
                            .flex_col()
                            .flex_1()
                            .gap_2()
                            .when(!waiting, |s| s.child(artwork(Art::Search, 168.)))
                            .child(text(empty, 14., p.muted)),
                    )
                })
                .when(!results.rows.is_empty(), |s| s.child(list)),
        )
        .child(footer)
    }
}
