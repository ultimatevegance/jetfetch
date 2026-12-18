use super::*;
use crate::feeds::{self, BUILTINS, Collection, Entry, FeedSource, Kind, Resolution};
use crate::video::web_url;
use std::collections::{HashMap, VecDeque};
mod gallery;
mod pager;
use pager::Pages;

#[derive(Default)]
enum Loading {
    #[default]
    Unloaded,
    Idle,
    Feed,
}

/// Two requests cover both editions of a chart. A busy source can be
/// superseded, but only the most recent selection may queue more work.
#[derive(Default)]
struct Requests {
    generation: u64,
    active: usize,
    outstanding: usize,
    queued: VecDeque<FeedSource>,
}

impl Requests {
    fn reset(&mut self, sources: Vec<FeedSource>) {
        self.generation += 1;
        self.outstanding = sources.len();
        self.queued = sources.into();
    }

    fn next(&mut self) -> Option<(u64, FeedSource)> {
        if self.active >= 2 {
            return None;
        }
        let source = self.queued.pop_front()?;
        self.active += 1;
        Some((self.generation, source))
    }

    fn finish(&mut self, generation: u64) -> bool {
        self.active -= 1;
        if generation != self.generation {
            return false;
        }
        self.outstanding -= 1;
        true
    }
}

pub(super) struct Subscriptions {
    pub input: Entity<InputState>,
    pub search: Entity<InputState>,
    source: String,
    collection: Option<Collection>,
    entries: Vec<Entry>,
    jump: Entity<InputState>,
    offset: usize,
    selected: usize,
    requests: Requests,
    resolution: Option<Resolution>,
    // Source page → exact entry. A later chart may change a title's rank.
    editions: HashMap<String, usize>,
    list_id: usize,
    state: Loading,
    error: Option<String>,
}

impl Subscriptions {
    pub fn new(window: &mut Window, cx: &mut Context<Downloader>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("feed_hint")));
        cx.subscribe_in(&input, window, |app, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && app.panel.is_none()
                && app.filter == Filter::Feeds
                && app.feeds.collection.is_none()
            {
                app.subscribe(w, cx);
            }
        })
        .detach();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("feed_search")));
        cx.subscribe_in(&search, window, |app, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::Change) {
                app.feeds.move_to(0);
                app.feeds.jump.update(cx, |s, cx| s.set_value("", w, cx));
            }
            cx.notify();
        })
        .detach();
        Self {
            input,
            search,
            source: BUILTINS[0].1.into(),
            collection: Some(Collection::OpenFilms),
            entries: Vec::new(),
            jump: cx.new(|cx| InputState::new(window, cx)),
            offset: 0,
            selected: 0,
            requests: Requests::default(),
            resolution: None,
            editions: HashMap::new(),
            list_id: 0,
            state: Loading::Unloaded,
            error: None,
        }
    }
    pub fn unloaded(&self) -> bool {
        matches!(self.state, Loading::Unloaded)
    }
    // A newly added feed can finish loading before its settings are saved.
    // Only replay it for that addition: unrelated settings changes must not
    // extend the lifetime of an existing snapshot.
    pub(super) fn remember_added(&self, discovery: &discovery::Discovery, old: &[String]) {
        if !old.contains(&self.source) {
            self.remember(discovery);
        }
    }

    fn remember(&self, discovery: &discovery::Discovery) {
        if self.collection.is_none() && matches!(self.state, Loading::Idle) && self.error.is_none()
        {
            discovery
                .catalogs
                .remember_feed(&self.source, &self.entries);
        }
    }
    fn move_to(&mut self, offset: usize) {
        self.offset = offset;
        self.list_id += 1;
    }
    fn reset(&mut self, sources: Vec<FeedSource>) {
        self.requests.reset(sources);
        self.state = Loading::Unloaded;
        self.entries.clear();
        self.editions.clear();
        self.error = None;
        self.move_to(0);
    }
    pub fn invalidate(&mut self) {
        self.reset(Vec::new());
    }
}

fn hostname(raw: &str) -> String {
    web_url(raw)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default()
}

impl Downloader {
    pub(super) fn browse_resources(
        &mut self,
        popular: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let collection = popular.then_some(Collection::PopularMovies);
        if self.feeds.collection != collection {
            self.feeds.collection = collection;
            self.feeds.invalidate();
        }
        self.feeds
            .search
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.select(Filter::Feeds, window, cx);
        if !popular {
            self.feeds.input.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    pub(super) fn refresh_feed(&mut self, cx: &mut Context<Self>) {
        self.retry_covers();
        let feeds = &mut self.feeds;
        let sources = feeds.collection.map_or_else(
            || vec![FeedSource::Rss(feeds.source.clone())],
            Collection::sources,
        );
        feeds.reset(sources);
        feeds.selected = 0;
        feeds.state = Loading::Feed;
        self.run_feed_requests(cx);
    }

    fn run_feed_requests(&mut self, cx: &mut Context<Self>) {
        while let Some((id, source)) = self.feeds.requests.next() {
            let proxy = self.library.settings.proxy.clone();
            let call = cx
                .background_executor()
                .spawn(async move { source.load(&proxy) });
            cx.spawn(async move |view, cx| {
                let response = call.await;
                let _ = view.update(cx, move |app, cx| {
                    let feeds = &mut app.feeds;
                    if feeds.requests.finish(id) {
                        match response {
                            Ok(entries) => {
                                feeds.entries.extend(entries);
                                // Keep indices stable when a second chart arrives.
                                let mut seen = HashSet::new();
                                feeds.entries.retain(|e| seen.insert(e.target.clone()));
                                feeds.list_id += 1;
                            }
                            Err(error) => feeds.error = Some(error.to_string()),
                        }
                        if feeds.requests.outstanding == 0 {
                            feeds.state = Loading::Idle;
                            feeds.remember(&app.discovery);
                        }
                    }
                    app.run_feed_requests(cx);
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn load_feed(&mut self, source: String, cx: &mut Context<Self>) {
        self.feeds.collection = None;
        self.feeds.source = source;
        self.refresh_feed(cx);
    }

    fn subscribe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.feeds.input.read(cx).value().to_string();
        let Ok(mut url) = web_url(raw.trim()) else {
            self.message(t("invalid_feed"), cx);
            return;
        };
        url.set_fragment(None);
        let settings = &self.library.settings;
        let source = url.to_string();
        if !BUILTINS.iter().any(|(_, s)| *s == source) && !settings.feeds.contains(&source) {
            if settings.feeds.len() >= 24 {
                self.message(t("feed_limit"), cx);
                return;
            }
            self.send(Command::Subscribe(source.clone()), cx);
        }
        self.feeds
            .input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.feeds
            .search
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.load_feed(source, cx);
    }

    pub(super) fn open_entry(
        &mut self,
        entry: &Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel.is_some() || self.submitting {
            return;
        }
        match entry.kind {
            Kind::Page => cx.open_url(&entry.target),
            Kind::Magnet | Kind::Direct => {
                self.show(Panel::New, window, cx);
                self.links
                    .update(cx, |s, cx| s.set_value(entry.target.clone(), window, cx));
                if entry.kind == Kind::Direct
                    && entry
                        .target
                        .starts_with("https://video.blender.org/object-storage/web_videos/")
                {
                    let name =
                        crate::video::Quality::Best.filename(&entry.resolution().map_or_else(
                            || entry.title.clone(),
                            |resolution| format!("{} - {}", entry.title, resolution.label()),
                        ));
                    self.filename
                        .update(cx, |s, cx| s.set_value(name, window, cx));
                }
            }
            Kind::Torrent => {
                self.show(Panel::New, window, cx);
                let target = entry.target.clone();
                let hash = entry.hash.clone();
                let proxy = self.library.settings.proxy.clone();
                self.review_torrent(
                    move || feeds::torrent(&target, &proxy, hash.as_deref()),
                    window,
                    cx,
                );
            }
        }
    }

    pub(super) fn feeds_page(
        &self,
        p: Palette,
        compact: bool,
        width: Pixels,
        cx: &Context<Self>,
    ) -> Div {
        let f = &self.feeds;
        let gallery = f.collection.is_some();
        let editions = f.collection.is_some_and(Collection::has_editions);
        let inline = editions && width >= px(1070.);
        let mut tabs = segments(p);
        for (show, key) in [(true, "recommended"), (false, "rss_tab")] {
            tabs = tabs.child(
                segment(key, t(key), show == gallery, p).on_click(cx.listener(
                    move |app, _, w, cx| {
                        if app.feeds.collection.is_some() != show {
                            app.feeds.search.update(cx, |s, cx| s.set_value("", w, cx));
                            app.feeds.collection = show.then_some(Collection::OpenFilms);
                            app.refresh_feed(cx);
                        }
                    },
                )),
            );
        }
        let header = row()
            .h(px(74.))
            .flex_shrink_0()
            .gap_3()
            .child(
                drag_bar().flex().h_full().items_center().flex_1().child(
                    text(t("subscriptions"), if compact { 22. } else { 25. }, p.ink)
                        .font_weight(FontWeight::BOLD),
                ),
            )
            .child(tabs)
            .when(inline, |s| {
                s.child(self.resolution_filter(f.resolution, p, cx))
            })
            .child(
                row()
                    .gap_2()
                    .px_3()
                    .w(px(if compact || inline { 170. } else { 218. }))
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
            .child(
                tool("refresh", t("refresh"), Icon::RefreshCw, p)
                    .when(matches!(f.state, Loading::Feed), |s| s.opacity(0.45))
                    .when(!matches!(f.state, Loading::Feed), |s| {
                        s.on_click(cx.listener(|app, _, _, cx| app.refresh_feed(cx)))
                    }),
            );
        let query = f.search.read(cx).value().trim().to_lowercase();
        let indices: Vec<_> = f
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                (query.is_empty()
                    || item.title.to_lowercase().contains(&query)
                    || item.summary.to_lowercase().contains(&query)
                    || item.date.to_lowercase().contains(&query))
                .then_some(i)
            })
            .collect();
        let padding = if compact { 18. } else { 28. };
        let body = if let Some(collection) = f.collection {
            let available = f32::from(width) - if compact { 188. } else { 213. } - 2. * padding;
            self.gallery(collection, indices, available, p, cx)
        } else {
            self.rss_view(indices, p, compact, cx)
        };
        col()
            .h_full()
            .flex_1()
            .min_w_0()
            .px(px(padding))
            .bg(p.main)
            .child(header)
            .when(editions && !inline, |s| {
                s.child(row().flex_shrink_0().pb_2().child(self.resolution_filter(
                    f.resolution,
                    p,
                    cx,
                )))
            })
            .child(body)
    }

    pub(super) fn resolution_filter(
        &self,
        selected: Option<Resolution>,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let mut control = segments(p);
        for (i, value) in std::iter::once(None)
            .chain(Resolution::ALL.map(Some))
            .enumerate()
        {
            let label = value.map_or_else(|| t("any_quality"), Resolution::label);
            control = control.child(
                segment(("resolution", i), label, selected == value, p)
                    .aria_selected(selected == value)
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.filter == Filter::Torrents {
                            app.discovery.set_resolution(value);
                        } else {
                            app.feeds.resolution = value;
                            app.feeds.editions.clear();
                            app.feeds.move_to(0);
                            app.feeds.jump.update(cx, |s, cx| s.set_value("", w, cx));
                        }
                        cx.notify();
                    })),
            );
        }
        control
    }

    fn rss_view(&self, indices: Vec<usize>, p: Palette, compact: bool, cx: &Context<Self>) -> Div {
        let f = &self.feeds;
        let custom = self.library.settings.feeds.contains(&f.source);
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
                            app.send(Command::Unsubscribe(app.feeds.source.clone()), cx);
                            app.load_feed(BUILTINS[0].1.into(), cx);
                        },
                    )),
                )
            });
        let count = indices.len();
        let pages = Pages::new(count, 25, f.offset);
        let indices = indices[pages.range()].to_vec();
        let selected = if indices.contains(&f.selected) {
            Some(f.selected)
        } else {
            indices.first().copied()
        };
        let view = cx.entity();
        let busy = matches!(f.state, Loading::Feed);
        let entries = uniform_list(
            ("subscription-feed", f.list_id),
            indices.len(),
            move |range, _, cx| {
                view.update(cx, |app, cx| {
                    range
                        .filter_map(|n| {
                            let i = *indices.get(n)?;
                            let item = app.feeds.entries.get(i)?.clone();
                            let image = item.cover.as_deref().and_then(|url| app.cover(url, cx));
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
                                            .size(px(42.))
                                            .flex_shrink_0()
                                            .overflow_hidden()
                                            .rounded(px(10.))
                                            .bg(if on { p.blue.alpha(0.14) } else { p.subtle })
                                            .when(image.is_none(), |s| {
                                                s.child(icon(
                                                    match item.kind {
                                                        Kind::Torrent => Icon::Boxes,
                                                        Kind::Magnet => Icon::Link,
                                                        Kind::Direct => Icon::ArrowDownToLine,
                                                        Kind::Page => Icon::ExternalLink,
                                                    },
                                                    17.,
                                                    if on { p.blue } else { p.dim },
                                                ))
                                            })
                                            .when_some(image, |s, image| {
                                                s.child(
                                                    img(image)
                                                        .size_full()
                                                        .rounded(px(10.))
                                                        .object_fit(ObjectFit::Cover),
                                                )
                                            }),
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
                                    .child(
                                        tool(
                                            ("get-rss", i),
                                            if item.kind == Kind::Page {
                                                t("open_page")
                                            } else {
                                                t("start")
                                            },
                                            if item.kind == Kind::Page {
                                                Icon::ExternalLink
                                            } else {
                                                Icon::ArrowDownToLine
                                            },
                                            p,
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, w, cx| {
                                                cx.stop_propagation();
                                                app.open_entry(&item, w, cx);
                                            }),
                                        ),
                                    )
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.feeds.selected = i;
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
                s.child(
                    center()
                        .flex_col()
                        .flex_1()
                        .gap_2()
                        .when(!busy && f.error.is_none(), |s| {
                            s.child(artwork(Art::Search, 148.))
                        })
                        .child(text(
                            if busy { t("loading") } else { t("feed_empty") },
                            14.,
                            p.muted,
                        )),
                )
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
                Kind::Direct => t("start"),
            };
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
                        .when_some(entry.page.clone(), |s, url| {
                            s.child(
                                clickable("rss-original", t("open_page"))
                                    .gap_1()
                                    .justify_start()
                                    .child(text(t("open_page"), 13., p.blue))
                                    .child(icon(Icon::ArrowUpRight, 14., p.blue))
                                    .on_click(move |_, _, cx| cx.open_url(&url)),
                            )
                        })
                        .child(text(entry.date.clone(), 12., p.muted))
                        .when_some(entry.size, |s, n| s.child(text(bytes(n), 14., p.blue)))
                        .when(!entry.summary.is_empty(), |s| {
                            s.child(text(entry.summary.clone(), 13., p.dim))
                        }),
                )
                .child(
                    pill("open-entry", label, p, true)
                        .child(label)
                        .on_click(cx.listener(move |app, _, w, cx| app.open_entry(&entry, w, cx))),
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
            .flex_1()
            .min_h_0()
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
            .child(
                row()
                    .h(px(50.))
                    .flex_shrink_0()
                    .gap_3()
                    .child(
                        text(hostname(&f.source), 12., p.muted)
                            .min_w_0()
                            .flex_1()
                            .truncate(),
                    )
                    .when(pages.len() > 1, |s| s.child(self.pager(pages, p, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Collection, FeedSource, Requests};

    #[test]
    fn latest_feed_wins_and_superseded_requests_keep_their_slots() {
        let mut requests = Requests::default();
        requests.reset(Collection::PopularMovies.sources());
        let (old, first) = requests.next().unwrap();
        assert_eq!(first, FeedSource::Chart(207));
        assert_eq!(requests.next(), Some((old, FeedSource::Chart(211))));
        for _ in 0..40 {
            requests.reset(Collection::Movies.sources());
            assert!(requests.next().is_none());
        }
        requests.reset(Collection::PopularShows.sources());
        assert!(!requests.finish(old));
        let (new, next) = requests.next().unwrap();
        assert_eq!(next, FeedSource::Chart(208));
        assert!(requests.next().is_none());
        assert!(!requests.finish(old));
        assert_eq!(requests.next(), Some((new, FeedSource::Chart(212))));
        assert!(requests.finish(new));
        assert!(requests.finish(new));
        assert_eq!((requests.active, requests.outstanding), (0, 0));
    }
}
