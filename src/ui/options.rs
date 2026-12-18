use super::*;
use crate::search::Source;
use crate::torrent::SeedLimits;
use anyhow::{Context as _, Result, ensure};
use dialogs::{field, label};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum SettingsTab {
    General,
    Network,
    Torrents,
    Search,
    About,
}

pub(super) struct Options {
    pub tab: SettingsTab,
    limit: Entity<InputState>,
    proxy: Entity<InputState>,
    trackers: Entity<TextareaState>,
    indexers: Entity<TextareaState>,
    seed_enabled: bool,
    minutes: Entity<InputState>,
    ratio: Entity<InputState>,
}

impl Options {
    pub fn new(window: &mut Window, cx: &mut Context<Downloader>) -> Self {
        Self {
            tab: SettingsTab::General,
            limit: cx.new(|cx| InputState::new(window, cx).placeholder("0")),
            proxy: cx.new(|cx| InputState::new(window, cx).placeholder("http://127.0.0.1:7890")),
            trackers: cx.new(|cx| {
                TextareaState::new(window, cx).rows(4).placeholder(
                    "https://tracker.example.org/announce\nudp://tracker.example.org:6969/announce",
                )
            }),
            indexers: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .placeholder("http://127.0.0.1:9696/1/api?apikey=…")
            }),
            seed_enabled: false,
            minutes: cx.new(|cx| InputState::new(window, cx).placeholder("0")),
            ratio: cx.new(|cx| InputState::new(window, cx).placeholder("0")),
        }
    }

    pub fn load(&mut self, settings: &Settings, window: &mut Window, cx: &mut Context<Downloader>) {
        self.tab = SettingsTab::General;
        self.seed_enabled = settings.seeding.enabled();
        let limits = if self.seed_enabled {
            settings.seeding
        } else {
            SeedLimits {
                minutes: 30.,
                ratio: 1.,
            }
        };
        for (field, value) in [
            (&self.limit, settings.limit_kib.to_string()),
            (&self.proxy, settings.proxy.clone()),
            (&self.minutes, limits.minutes.to_string()),
            (&self.ratio, limits.ratio.to_string()),
        ] {
            field.update(cx, |s, cx| s.set_value(value, window, cx));
        }
        self.trackers.update(cx, |s, cx| {
            s.set_value(settings.trackers.join("\n"), window, cx)
        });
        let indexers = settings
            .search_sources
            .iter()
            .filter_map(|source| match source {
                Source::Torznab(url) => Some(url.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        self.indexers
            .update(cx, |s, cx| s.set_value(indexers.join("\n"), window, cx));
    }

    pub fn read(&mut self, draft: &Settings, cx: &Context<Downloader>) -> Result<Settings> {
        let mut next = draft.clone();
        let tab = self.tab;
        self.tab = SettingsTab::Network;
        next.limit_kib = self
            .limit
            .read(cx)
            .value()
            .trim()
            .parse()
            .ok()
            .context(t("limit_error"))?;
        next.proxy = crate::proxy::normalize(&self.proxy.read(cx).value())?;
        self.tab = SettingsTab::Torrents;
        let entries: Vec<_> = self
            .trackers
            .read(cx)
            .value()
            .lines()
            .map(str::to_owned)
            .collect();
        next.trackers = crate::torrent::trackers(&entries)?;
        next.seeding = if self.seed_enabled {
            let number = |field: &Entity<InputState>| -> Result<f64> {
                field
                    .read(cx)
                    .value()
                    .trim()
                    .parse()
                    .ok()
                    .context(t("seed_error"))
            };
            let limits = SeedLimits {
                minutes: number(&self.minutes)?,
                ratio: number(&self.ratio)?,
            };
            limits.validate()?;
            ensure!(limits.enabled(), t("seed_required"));
            limits
        } else {
            SeedLimits::default()
        };
        self.tab = SettingsTab::Search;
        next.search_sources
            .retain(|source| !matches!(source, Source::Torznab(_)));
        next.search_sources.extend(
            self.indexers
                .read(cx)
                .value()
                .lines()
                .map(|s| Source::Torznab(s.to_owned())),
        );
        next.search_sources = crate::search::normalize(&next.search_sources)?;
        self.tab = tab;
        Ok(next)
    }
}

impl Downloader {
    pub(super) fn settings_form(&self, p: Palette, short: bool, cx: &Context<Self>) -> Div {
        let mut tabs = segments(p);
        for (tab, id, name) in [
            (SettingsTab::General, "general-tab", t("general")),
            (SettingsTab::Network, "network-tab", t("network_settings")),
            (SettingsTab::Torrents, "bt-tab", "BitTorrent"),
            (SettingsTab::Search, "search-tab", t("search_tab")),
            (SettingsTab::About, "about-tab", t("about")),
        ] {
            tabs = tabs.child(
                segment(id, name, self.options.tab == tab, p)
                    .flex_1()
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.options.tab = tab;
                        app.modal_focus.focus(w, cx);
                        app.error = None;
                        cx.notify();
                    })),
            );
        }
        col().gap_4().child(tabs).child(match self.options.tab {
            SettingsTab::General => self.general_form(p, cx),
            SettingsTab::Network => self.network_form(p, cx),
            SettingsTab::Torrents => self.bt_form(p, short, cx),
            SettingsTab::Search => self.search_form(p, short, cx),
            SettingsTab::About => self.about_form(p, cx),
        })
    }

    fn search_form(&self, p: Palette, short: bool, cx: &Context<Self>) -> Div {
        let mut providers = col().gap_1();
        for pair in Source::BUILTINS.chunks(2) {
            let mut choices = row().gap_2();
            for source in pair {
                let on = self.draft.search_sources.contains(source);
                let name = source.label();
                let source = source.clone();
                choices = choices.child(
                    clickable(SharedString::from(name.clone()), name.clone())
                        .flex_1()
                        .justify_start()
                        .h(px(if short { 30. } else { 34. }))
                        .gap_2()
                        .px_2()
                        .rounded_lg()
                        .hover(move |s| s.bg(p.hover))
                        .child(icon(
                            if on { Icon::SquareCheck } else { Icon::Square },
                            17.,
                            if on { p.blue } else { p.muted },
                        ))
                        .child(text(name, 14., p.ink))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let sources = &mut app.draft.search_sources;
                            if sources.contains(&source) {
                                sources.retain(|s| s != &source);
                            } else {
                                sources.push(source.clone());
                            }
                            cx.notify();
                        })),
                );
            }
            providers = providers.child(choices);
        }
        col()
            .gap(px(if short { 8. } else { 12. }))
            .child(label(t("torrent_sources"), p))
            .child(providers)
            .child(text(t("source_privacy"), 12., p.muted))
            .child(div().h(px(1.)).bg(p.line))
            .child(label(t("custom_indexers"), p))
            .child(
                div().bg(p.subtle).rounded(px(12.)).p_3().child(
                    Textarea::new(&self.options.indexers)
                        .aria_label(t("custom_indexers"))
                        .appearance(false)
                        .h(px(if short { 46. } else { 64. }))
                        .text_size(px(13.)),
                ),
            )
            .child(text(t("indexer_hint"), 12., p.muted))
    }

    fn network_form(&self, p: Palette, cx: &Context<Self>) -> Div {
        let setting = |key, control| {
            row()
                .justify_between()
                .child(label(t(key), p))
                .child(control)
        };
        let choices =
            |key: &'static str, values: &[u8], current: u8, set: fn(&mut Settings, u8)| {
                let mut controls = segments(p);
                for &n in values {
                    let value = if n == 0 {
                        t("off").to_string()
                    } else {
                        n.to_string()
                    };
                    controls = controls.child(
                        segment((key, n as usize), value, current == n, p).on_click(cx.listener(
                            move |app, _, _, cx| {
                                set(&mut app.draft, n);
                                cx.notify();
                            },
                        )),
                    );
                }
                setting(key, controls)
            };
        col()
            .gap(px(14.))
            .child(choices(
                "parallel",
                &[1, 2, 3, 4, 6, 8, 12],
                self.draft.parallel,
                |s, n| s.parallel = n,
            ))
            .child(choices(
                "connections",
                &[1, 2, 4, 8, 12, 16],
                self.draft.connections,
                |s, n| s.connections = n,
            ))
            .child(setting(
                "limit",
                row()
                    .gap_2()
                    .child(field(&self.options.limit, t("limit"), p).w(px(93.)))
                    .child(text(t("limit_hint"), 12., p.muted)),
            ))
            .child(div().h(px(1.)).bg(p.line))
            .child(
                col()
                    .gap_2()
                    .child(choices(
                        "retry_limit",
                        &[0, 1, 3, 5, 10],
                        self.draft.retry_limit,
                        |s, n| s.retry_limit = n,
                    ))
                    .child(text(t("retry_hint"), 12., p.muted)),
            )
            .child(
                col()
                    .gap_2()
                    .child(label(t("proxy"), p))
                    .child(field(&self.options.proxy, t("proxy"), p))
                    .child(text(t("proxy_hint"), 12., p.muted)),
            )
    }

    fn bt_form(&self, p: Palette, short: bool, cx: &Context<Self>) -> Div {
        let active = self.options.seed_enabled;
        let mut toggle = segments(p);
        for (enabled, key) in [(false, "off"), (true, "on")] {
            toggle = toggle.child(
                segment(("seed", enabled as usize), t(key), enabled == active, p).on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.options.seed_enabled = enabled;
                        app.error = None;
                        cx.notify();
                    }),
                ),
            );
        }
        let input = |key, state: &Entity<InputState>| {
            col()
                .gap_2()
                .flex_1()
                .min_w_0()
                .child(label(t(key), p))
                .child(field(state, t(key), p))
        };
        col()
            .gap(px(if short { 9. } else { 12. }))
            .child(
                row()
                    .justify_between()
                    .child(label(t("tracker_list"), p))
                    .child(
                        clickable("clear-trackers", t("clear_trackers"))
                            .child(text(t("clear_trackers"), 12., p.blue))
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.options
                                    .trackers
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                app.error = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div().bg(p.subtle).rounded(px(12.)).p_3().child(
                    Textarea::new(&self.options.trackers)
                        .aria_label(t("tracker_list"))
                        .appearance(false)
                        .h(px(if short { 52. } else { 86. }))
                        .text_size(px(13.)),
                ),
            )
            .child(text(t("tracker_hint"), 12., p.muted))
            .child(div().h(px(1.)).bg(p.line))
            .child(
                row()
                    .justify_between()
                    .child(label(t("seed_enable"), p))
                    .child(toggle),
            )
            .when(active, |s| {
                s.child(
                    row()
                        .gap_4()
                        .child(input("seed_minutes", &self.options.minutes))
                        .child(input("seed_ratio", &self.options.ratio)),
                )
                .child(text(t("seed_hint"), 12., p.muted))
            })
            .child(text(
                if active {
                    t("seed_warning")
                } else {
                    t("bt_hint")
                },
                12.,
                if active { p.orange } else { p.muted },
            ))
    }
}
