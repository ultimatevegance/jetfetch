use super::*;
use crate::feeds::{self, BUILTINS, Entry, Kind};
use crate::video::web_url;

#[derive(Default)]
enum Loading {
    #[default]
    Idle,
    Feed,
    Metadata,
}

pub(super) struct Subscriptions {
    pub input: Entity<InputState>,
    pub search: Entity<InputState>,
    source: String,
    entries: Vec<Entry>,
    selected: usize,
    request: u64,
    state: Loading,
    error: Option<String>,
}

impl Subscriptions {
    pub fn new(window: &mut Window, cx: &mut Context<Downloader>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("feed_hint")));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("feed_search")));
        cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        Self {
            input,
            search,
            source: String::new(),
            entries: Vec::new(),
            selected: 0,
            request: 0,
            state: Loading::Idle,
            error: None,
        }
    }
    pub fn unloaded(&self) -> bool {
        self.source.is_empty()
    }
}

fn hostname(raw: &str) -> String {
    web_url(raw)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default()
}

impl Downloader {
    pub(super) fn load_feed(&mut self, source: String, cx: &mut Context<Self>) {
        let feeds = &mut self.feeds;
        feeds.request += 1;
        let id = feeds.request;
        feeds.state = Loading::Feed;
        feeds.error = None;
        feeds.selected = 0;
        feeds.source = source.clone();
        feeds.entries.clear();
        let call = cx
            .background_executor()
            .spawn(async move { feeds::fetch(&source) });
        cx.spawn(async move |view, cx| {
            let response = call.await;
            let _ = view.update(cx, move |app, cx| {
                let feeds = &mut app.feeds;
                if id != feeds.request {
                    return;
                }
                feeds.state = Loading::Idle;
                match response {
                    Ok(entries) => feeds.entries = entries,
                    Err(error) => feeds.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn subscribe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.feeds.input.read(cx).value().to_string();
        let Ok(url) = web_url(&raw) else {
            self.message(t("invalid_feed"), cx);
            return;
        };
        let mut settings = self.library.settings.clone();
        let source = url.to_string();
        if !BUILTINS.iter().any(|(_, s)| *s == source) && !settings.feeds.contains(&source) {
            if settings.feeds.len() >= 24 {
                self.message(t("feed_limit"), cx);
                return;
            }
            settings.feeds.push(source.clone());
            self.send(Command::Configure(settings), cx);
        }
        self.feeds
            .input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.feeds
            .search
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.load_feed(source, cx);
    }

    fn open_entry(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        match entry.kind {
            Kind::Page => cx.open_url(&entry.target),
            Kind::Magnet => {
                self.show(Panel::New, window, cx);
                self.links
                    .update(cx, |s, cx| s.set_value(entry.target.clone(), window, cx));
            }
            Kind::Torrent => {
                self.feeds.request += 1;
                let id = self.feeds.request;
                self.feeds.state = Loading::Metadata;
                self.feeds.error = None;
                let target = entry.target.clone();
                let call = cx
                    .background_executor()
                    .spawn(async move { feeds::torrent(&target) });
                cx.spawn_in(window, async move |view, cx| {
                    let response = call.await;
                    let _ = view.update_in(cx, move |app, w, cx| {
                        if id != app.feeds.request {
                            return;
                        }
                        app.feeds.state = Loading::Idle;
                        if app.panel.is_none() && app.filter == Filter::Feeds {
                            match response {
                                Ok(meta) => {
                                    app.show(Panel::New, w, cx);
                                    app.torrent = Some(meta.into());
                                    app.modal_focus.focus(w, cx);
                                }
                                Err(error) => app.feeds.error = Some(error.to_string()),
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
            }
        }
    }

    pub(super) fn feeds_page(&self, p: Palette, compact: bool, cx: &Context<Self>) -> Div {
        let f = &self.feeds;
        let custom = self.library.settings.feeds.contains(&f.source);
        let header = row()
            .h(px(74.))
            .flex_shrink_0()
            .gap_3()
            .child(
                drag_bar()
                    .flex()
                    .h_full()
                    .items_center()
                    .flex_1()
                    .child(text(t("subscriptions"), 25., p.ink).font_weight(FontWeight::BOLD)),
            )
            .child(
                row()
                    .gap_2()
                    .px_3()
                    .w(px(if compact { 190. } else { 240. }))
                    .h(px(36.))
                    .bg(p.subtle)
                    .rounded_full()
                    .child(icon(Icon::Search, 15., p.muted))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&f.search)
                                .appearance(false)
                                .cleanable(true)
                                .aria_label(t("feed_search"))
                                .text_size(px(13.)),
                        ),
                    ),
            )
            .child(tool("refresh", t("refresh"), Icon::RefreshCw, p).on_click(
                cx.listener(|app, _, _, cx| app.load_feed(app.feeds.source.clone(), cx)),
            ));
        let mut sources = row()
            .id("feed-sources")
            .gap_2()
            .overflow_x_scroll()
            .min_w_0()
            .flex_1();
        let sites = BUILTINS
            .iter()
            .map(|(n, l)| (n.to_string(), l.to_string()))
            .chain(
                self.library
                    .settings
                    .feeds
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (format!("{}  ·  {}", i + 1, hostname(s)), s.to_owned())),
            );
        for (i, (name, link)) in sites.enumerate() {
            let on = f.source == link;
            sources = sources.child(
                clickable(("feed-source", i), name.clone())
                    .px_3()
                    .h(px(34.))
                    .rounded(px(11.))
                    .gap_2()
                    .bg(if on { p.tint } else { p.subtle })
                    .hover(move |s| s.bg(if on { p.tint } else { p.hover }))
                    .child(icon(Icon::Rss, 14., if on { p.blue } else { p.orange }))
                    .child(
                        text(name, 13., if on { p.blue } else { p.dim })
                            .max_w(px(202.))
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.feeds.search.update(cx, |s, cx| s.set_value("", w, cx));
                        app.load_feed(link.clone(), cx);
                    })),
            );
        }
        let sources = row()
            .gap_2()
            .h(px(39.))
            .flex_shrink_0()
            .child(sources)
            .when(custom, |s| {
                s.child(
                    tool("unsubscribe", t("unsubscribe"), Icon::Trash, p).on_click(cx.listener(
                        |app, _, _, cx| {
                            let mut settings = app.library.settings.clone();
                            settings.feeds.retain(|s| s != &app.feeds.source);
                            app.send(Command::Configure(settings), cx);
                            app.load_feed(BUILTINS[0].1.into(), cx);
                        },
                    )),
                )
            });
        let query = f.search.read(cx).value().trim().to_lowercase();
        let indices: Vec<_> = f
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                (query.is_empty()
                    || item.title.to_lowercase().contains(&query)
                    || item.summary.to_lowercase().contains(&query))
                .then_some(i)
            })
            .collect();
        let count = indices.len();
        let selected = if indices.contains(&f.selected) {
            Some(f.selected)
        } else {
            indices.first().copied()
        };
        let view = cx.entity();
        let busy = matches!(f.state, Loading::Feed);
        let entries = uniform_list(
            ("subscription-feed", f.request as usize),
            count,
            move |range, _, cx| {
                view.update(cx, |app, cx| {
                    range
                        .filter_map(|n| {
                            let i = *indices.get(n)?;
                            let item = app.feeds.entries.get(i)?;
                            let on = selected == Some(i);
                            let date = item.date.chars().take(16).collect::<String>();
                            Some(
                                clickable(("feed-entry", i), item.title.clone())
                                    .h(px(66.))
                                    .w_full()
                                    .px_3()
                                    .gap_3()
                                    .rounded(px(12.))
                                    .when(on, |s| s.bg(p.tint))
                                    .when(!on, |s| s.hover(move |s| s.bg(p.hover)))
                                    .child(
                                        center()
                                            .size(px(34.))
                                            .rounded(px(10.))
                                            .bg(if on { p.blue.alpha(0.14) } else { p.subtle })
                                            .child(icon(
                                                match item.kind {
                                                    Kind::Torrent => Icon::Boxes,
                                                    Kind::Magnet => Icon::Link,
                                                    Kind::Page => Icon::ExternalLink,
                                                },
                                                17.,
                                                if on { p.blue } else { p.dim },
                                            )),
                                    )
                                    .child(
                                        col()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                text(
                                                    item.title.clone(),
                                                    14.,
                                                    if on { p.blue } else { p.ink },
                                                )
                                                .font_weight(FontWeight::MEDIUM)
                                                .truncate(),
                                            )
                                            .child(
                                                text(
                                                    format!("{}   {}", item.kind.label(), date),
                                                    12.,
                                                    p.muted,
                                                )
                                                .truncate(),
                                            ),
                                    )
                                    .child(icon(
                                        Icon::ChevronRight,
                                        15.,
                                        if on { p.blue } else { p.muted },
                                    ))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.feeds.selected = i;
                                        if matches!(app.feeds.state, Loading::Metadata) {
                                            app.feeds.request += 1;
                                            app.feeds.state = Loading::Idle;
                                        }
                                        app.feeds.error = None;
                                        cx.notify();
                                    })),
                            )
                        })
                        .collect()
                })
            },
        )
        .min_h_0()
        .flex_1();
        let list = card(p)
            .min_w_0()
            .flex_1()
            .p_2()
            .child(
                row()
                    .p_3()
                    .gap_2()
                    .child(text(t("items"), 15., p.ink).font_weight(FontWeight::SEMIBOLD))
                    .child(
                        text(count.to_string(), 12., p.blue)
                            .px_2()
                            .rounded_full()
                            .bg(p.tint),
                    ),
            )
            .when(count == 0, |s| {
                s.child(center().flex_1().child(text(
                    if busy { t("loading") } else { t("feed_empty") },
                    14.,
                    p.muted,
                )))
            })
            .when(count > 0, |s| s.child(entries));
        let mut preview = card(p)
            .w(px(if compact { 245. } else { 304. }))
            .p_4()
            .gap_3()
            .child(text(t("preview"), 15., p.ink).font_weight(FontWeight::SEMIBOLD));
        if let Some(entry) = selected.and_then(|i| f.entries.get(i)).cloned() {
            let source = if entry.kind == Kind::Magnet {
                hostname(&f.source)
            } else {
                hostname(&entry.target)
            };
            let label = match entry.kind {
                Kind::Torrent => t("review_torrent"),
                Kind::Page => t("open_page"),
                Kind::Magnet => t("review_magnet"),
            };
            let pending = matches!(f.state, Loading::Metadata);
            preview = preview
                .child(
                    col()
                        .id("preview-scroll")
                        .overflow_y_scroll()
                        .min_h_0()
                        .flex_1()
                        .gap_3()
                        .child(
                            row()
                                .gap_2()
                                .child(icon(Icon::Rss, 15., p.orange))
                                .child(text(source, 13., p.dim).truncate()),
                        )
                        .child(
                            text(entry.title.clone(), 17., p.ink).font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(text(entry.date.clone(), 12., p.muted))
                        .when_some(entry.size, |s, n| s.child(text(bytes(n), 14., p.blue)))
                        .when(!entry.summary.is_empty(), |s| {
                            s.child(text(entry.summary.clone(), 13., p.dim))
                        })
                        .when(entry.kind == Kind::Torrent, |s| {
                            s.child(text(t("feed_notice"), 13., p.muted))
                        }),
                )
                .child(
                    pill("open-entry", label, p, true)
                        .child(if pending { t("loading") } else { label })
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if !pending {
                                app.open_entry(&entry, w, cx)
                            }
                        })),
                );
        } else {
            preview = preview.child(text(t("feed_choose"), 13., p.muted));
        }
        let form = row()
            .gap_3()
            .flex_shrink_0()
            .h(px(43.))
            .child(
                row()
                    .px_3()
                    .gap_2()
                    .h(px(39.))
                    .flex_1()
                    .min_w_0()
                    .rounded(px(12.))
                    .bg(p.subtle)
                    .child(icon(Icon::Link, 16., p.muted))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&f.input)
                                .aria_label(t("feed_hint"))
                                .appearance(false)
                                .text_size(px(13.)),
                        ),
                    ),
            )
            .child(
                pill("subscribe", t("subscribe"), p, false)
                    .child(icon(Icon::Plus, 16., p.blue))
                    .child(t("subscribe"))
                    .on_click(cx.listener(|app, _, w, cx| app.subscribe(w, cx))),
            );
        col()
            .h_full()
            .flex_1()
            .min_w_0()
            .px(px(if compact { 18. } else { 28. }))
            .bg(p.main)
            .child(header)
            .child(sources)
            .when_some(f.error.clone(), |s, e| s.child(text(e, 13., p.red).mt_2()))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .flex_1()
                    .min_h_0()
                    .py_4()
                    .child(list)
                    .child(preview),
            )
            .child(form)
            .child(text(t("feed_privacy"), 12., p.muted).mt_2().mb_4())
    }
}
