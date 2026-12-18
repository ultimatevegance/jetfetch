use super::*;

#[derive(Clone, Copy)]
struct Grid {
    columns: usize,
    width: f32,
    height: f32,
}

const GAP: f32 = 16.;
const INSET: f32 = 6.;
const ART_RADIUS: f32 = 11.;

#[derive(Clone)]
struct Poster {
    active: usize,
    versions: Vec<(Resolution, usize)>,
}

fn title_key(item: &Entry) -> &str {
    item.page.as_deref().unwrap_or(&item.target)
}

// A series can have the same IMDb page for every episode. Only offer an
// inline quality switch for a matching season and episode.
fn episode(title: &str) -> Option<&str> {
    title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|word| {
            let Some(token) = word.strip_prefix(['S', 's']) else {
                return false;
            };
            let Some((season, episode)) = token.split_once(['E', 'e']) else {
                return false;
            };
            (1..=3).contains(&season.len())
                && (1..=4).contains(&episode.len())
                && season
                    .bytes()
                    .chain(episode.bytes())
                    .all(|c| c.is_ascii_digit())
        })
}

fn posters(
    collection: Collection,
    entries: &[Entry],
    mut indices: Vec<usize>,
    quality: Option<Resolution>,
    editions: &HashMap<String, usize>,
) -> Vec<Poster> {
    if !collection.has_editions() {
        return indices
            .into_iter()
            .map(|active| Poster {
                active,
                versions: Vec::new(),
            })
            .collect();
    }
    let mut groups: Vec<Vec<(Option<Resolution>, usize)>> = Vec::new();
    let mut by_title = HashMap::new();
    if matches!(
        collection,
        Collection::PopularMovies | Collection::PopularShows
    ) {
        indices.sort_by(|&a, &b| {
            let (a, b) = (&entries[a], &entries[b]);
            b.seeders.cmp(&a.seeders).then(a.hash.cmp(&b.hash))
        });
    }
    for i in indices {
        let item = &entries[i];
        let resolution = item.resolution();
        if quality.is_some() && resolution != quality {
            continue;
        }
        let index = *by_title.entry(title_key(item)).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[index].push((resolution, i));
    }
    groups
        .into_iter()
        .map(|group| {
            // Rank by the best seeded result, but keep an explicit selection
            // (including the exact episode and hash) while it passes the filters.
            let first = group[0].1;
            let active = editions
                .get(title_key(&entries[first]))
                .copied()
                .filter(|chosen| group.iter().any(|(_, i)| i == chosen))
                .unwrap_or(first);
            let mut versions = Vec::new();
            for (resolution, i) in group {
                let Some(q) = resolution else { continue };
                if collection == Collection::PopularShows
                    && i != active
                    && !episode(&entries[i].title)
                        .zip(episode(&entries[active].title))
                        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                {
                    continue;
                }
                if let Some((_, index)) = versions.iter_mut().find(|(r, _)| *r == q) {
                    if i == active {
                        *index = i;
                    }
                } else {
                    versions.push((q, i));
                }
            }
            versions.sort_unstable_by_key(|&(q, _)| q);
            Poster { active, versions }
        })
        .collect()
}

impl Grid {
    fn new(collection: Collection, available: f32) -> Self {
        // The official film artwork is portrait, LibriVox is square, and the
        // archive's video thumbnails are still frames.
        let (min_width, aspect) = match collection {
            Collection::OpenFilms => (147., 640. / 905.),
            Collection::PopularMovies | Collection::PopularShows => (147., 2. / 3.),
            Collection::Books | Collection::Chinese => (147., 1.),
            _ => (188., 1.5),
        };
        let columns = (((available + GAP) / (min_width + GAP)) as usize).clamp(1, 12);
        let width = ((available + GAP) / columns as f32 - GAP).floor();
        let height = ((width - 2. * (INSET + 1.)) / aspect).round().min(350.);
        Self {
            columns,
            width,
            height,
        }
    }
}

impl Downloader {
    pub(super) fn gallery(
        &self,
        collection: Collection,
        indices: Vec<usize>,
        available: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let grid = Grid::new(collection, available);
        let compact = available < 740.;
        let mut tabs = row()
            .id("collections")
            .gap(px(if compact { 4. } else { 6. }))
            .overflow_x_scroll()
            .flex_shrink_0()
            .h(px(38.));
        for (i, channel) in Collection::ALL.into_iter().enumerate() {
            let on = collection == channel;
            tabs = tabs.child(
                clickable(("collection", i), channel.label())
                    .px(px(if compact { 6. } else { 11. }))
                    .h(px(33.))
                    .rounded(px(11.))
                    .bg(if on { p.tint } else { p.subtle })
                    .hover(move |s| s.bg(if on { p.tint } else { p.hover }))
                    .child(
                        text(
                            channel.label(),
                            if compact { 12. } else { 13. },
                            if on { p.blue } else { p.dim },
                        )
                        .font_weight(FontWeight::MEDIUM),
                    )
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.feeds.collection != Some(channel) {
                            app.feeds.collection = Some(channel);
                            app.feeds.search.update(cx, |s, cx| s.set_value("", w, cx));
                            app.refresh_feed(cx);
                        }
                    })),
            );
        }
        let f = &self.feeds;
        let cards = posters(collection, &f.entries, indices, f.resolution, &f.editions);
        let count = cards.len();
        let rows_per_page = if grid.height < grid.width * 0.8 { 3 } else { 2 };
        let pages = Pages::new(count, grid.columns * rows_per_page, f.offset);
        let range = pages.range();
        let cards = cards[range.clone()].to_vec();
        let row_count = cards.len().div_ceil(grid.columns);
        let loading = matches!(f.state, Loading::Feed);
        let view = cx.entity();
        let rows = uniform_list(
            ("poster-grid", f.list_id),
            row_count,
            move |range, _, cx| {
                view.update(cx, |app, cx| {
                    range
                        .map(|index| {
                            let start = index * grid.columns;
                            let gap = if index + 1 < row_count { GAP } else { 2. };
                            let mut line = row().gap(px(GAP)).pb(px(gap)).w_full();
                            for card in &cards[start..(start + grid.columns).min(cards.len())] {
                                let i = card.active;
                                if let Some(entry) = app.feeds.entries.get(i).cloned() {
                                    line = line.child(app.poster(entry, card, grid, p, cx));
                                }
                            }
                            line
                        })
                        .collect()
                })
            },
        )
        .flex_1()
        .min_h_0();
        let credit = match collection {
            Collection::OpenFilms => "Blender Studio · CC BY",
            Collection::PopularMovies | Collection::PopularShows => t("popular_credit"),
            Collection::Books | Collection::Chinese => "LibriVox · Internet Archive",
            _ => "Internet Archive",
        };
        let footer = row()
            .gap_3()
            .h(px(54.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(p.line)
            .child(text(credit, 12., p.dim).min_w_0().truncate())
            .when(count > 0, |s| {
                s.child(
                    text(
                        format!("{}–{} / {count}", range.start + 1, range.end),
                        12.,
                        p.muted,
                    )
                    .flex_shrink_0(),
                )
            })
            .child(spacer())
            .when(count > 0, |s| s.child(self.pager(pages, p, cx)));
        col()
            .flex_1()
            .min_h_0()
            .child(tabs)
            .child(div().h(px(14.)).flex_shrink_0())
            .when_some(f.error.clone(), |s, error| {
                s.child(
                    row().gap_3().mb_3().child(text(error, 13., p.red)).child(
                        pill("retry-collection", t("retry"), p, false)
                            .h(px(32.))
                            .child(t("retry"))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.refresh_feed(cx);
                            })),
                    ),
                )
            })
            .when(count == 0, |s| {
                s.child(
                    center()
                        .flex_col()
                        .gap_2()
                        .flex_1()
                        .when(f.error.is_none(), |s| {
                            s.when(!loading, |s| s.child(artwork(Art::Search, 192.)))
                                .child(text(
                                    if loading {
                                        t("loading")
                                    } else {
                                        t("empty_search")
                                    },
                                    14.,
                                    p.muted,
                                ))
                        }),
                )
            })
            .when(count > 0, |s| s.child(rows))
            .child(footer)
    }

    fn poster(
        &mut self,
        entry: Entry,
        card_item: &Poster,
        grid: Grid,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let i = card_item.active;
        let image = entry.cover.as_deref().and_then(|url| self.cover(url, cx));
        let video = entry.kind == Kind::Direct;
        let chart = entry.kind == Kind::Magnet;
        let title_text = if chart { &entry.summary } else { &entry.title };
        let mut badges = row()
            .absolute()
            .right(px(6.))
            .bottom(px(6.))
            .rounded(px(7.))
            .bg(rgba(0x080d18db));
        if card_item.versions.len() > 1 {
            badges = badges.p(px(2.));
            for &(quality, index) in &card_item.versions {
                let on = i == index;
                let variant = &self.feeds.entries[index];
                let detail = format!(
                    "{} · {} · {}",
                    quality.label(),
                    variant.title,
                    variant.size.map(bytes).unwrap_or_default()
                );
                badges = badges.child(
                    clickable(("edition", index), detail.clone())
                        .h(px(23.))
                        .px(px(5.))
                        .rounded(px(5.))
                        .aria_selected(on)
                        .when(on, |s| s.bg(rgb(0x0068e8)))
                        .when(!on, |s| s.hover(|s| s.bg(rgba(0xffffff33))))
                        .child(
                            text(quality.label(), 11., rgb(0xffffff))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .tooltip(move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(w, cx)
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(entry) = app.feeds.entries.get(index) {
                                app.feeds
                                    .editions
                                    .insert(title_key(entry).to_owned(), index);
                            }
                            cx.notify();
                        })),
                );
            }
        } else {
            let label = card_item.versions.first().map_or("BT", |(r, _)| r.label());
            badges = badges
                .px(px(6.))
                .py(px(2.))
                .child(text(label, 11., rgb(0xffffff)).font_weight(FontWeight::SEMIBOLD));
        }
        let label = format!("{} · {}", t("start"), entry.title);
        let item = entry.clone();
        let cover = clickable(("poster", i), label.clone())
            .relative()
            .w_full()
            .h(px(grid.height))
            .bg(p.subtle)
            .rounded(px(ART_RADIUS))
            .overflow_hidden()
            .hover(|s| s.opacity(0.91))
            .when(image.is_none(), |s| {
                s.child(
                    col()
                        .items_center()
                        .justify_center()
                        .min_w_0()
                        .px_3()
                        .gap_2()
                        .child(icon(
                            if grid.height < grid.width * 0.8 || chart || video {
                                Icon::Film
                            } else {
                                Icon::BookOpen
                            },
                            24.,
                            p.muted,
                        ))
                        .child(
                            text(title_text.clone(), 13., p.dim)
                                .font_weight(FontWeight::MEDIUM)
                                .text_center()
                                .line_clamp(if grid.height < 160. { 1 } else { 3 }),
                        ),
                )
            })
            .when_some(image, |s, image| {
                // GPUI clips descendant bounds to a rectangle. Apply the
                // radius to the painted image itself as well as the placeholder.
                s.child(
                    img(image)
                        .size_full()
                        .rounded(px(ART_RADIUS))
                        .object_fit(ObjectFit::Cover),
                )
            })
            .child(badges)
            .on_click(cx.listener(move |app, _, w, cx| app.open_entry(&item, w, cx)));
        let mut title = clickable(
            ("original", i),
            format!("{} · {}", t("open_page"), entry.title),
        )
        .h(px(21.))
        .mt(px(5.))
        .gap_1()
        .justify_start()
        .w_full()
        .min_w_0()
        .child(
            text(title_text.clone(), 14., p.ink)
                .font_weight(FontWeight::SEMIBOLD)
                .min_w_0()
                .truncate(),
        );
        if let Some(url) = entry.page.clone() {
            let title_text = entry.title.clone();
            title = title
                .child(icon(Icon::ArrowUpRight, 13., p.muted))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(title_text.clone()).build(w, cx)
                })
                .hover(|s| s.opacity(0.73))
                .on_click(move |_, _, cx| cx.open_url(&url));
        }
        let mut details = if entry.target.ends_with(".zip") && video {
            "ZIP".to_string()
        } else if chart {
            String::new()
        } else {
            entry.date.chars().take(4).collect::<String>()
        };
        if let Some(size) = entry.size {
            if !details.is_empty() {
                details.push_str(" · ");
            }
            if entry.kind == Kind::Torrent {
                details.push('≈');
            }
            details.push_str(&bytes(size));
        }
        let seeders = entry.seeders;
        let download = clickable(("get-resource", i), label)
            .size(px(28.))
            .rounded(px(9.))
            .bg(p.tint)
            .hover(move |s| s.bg(p.blue.alpha(0.28)))
            .child(icon(Icon::ArrowDownToLine, 16., p.blue))
            .on_click(cx.listener(move |app, _, w, cx| app.open_entry(&entry, w, cx)));
        card(p)
            .rounded(px(ART_RADIUS + INSET + 1.))
            .p(px(INSET))
            .w(px(grid.width))
            .border_color(p.line)
            .hover(move |s| s.border_color(p.blue.alpha(0.55)).bg(p.dialog))
            .flex_shrink_0()
            .child(cover)
            .child(
                col().px_1().min_w_0().child(title).child(
                    row()
                        .gap_1()
                        .when_some(seeders, |s, seeds| {
                            s.child(icon(Icon::ArrowUp, 12., p.green))
                                .child(text(seeds.to_string(), 12., p.green).flex_shrink_0())
                        })
                        .child(text(details, 12., p.muted).min_w_0().flex_1().truncate())
                        .child(download),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Collection, FeedSource, HashMap, Resolution, episode, posters};
    use crate::feeds::bay;
    use serde_json::json;

    #[test]
    fn chart_groups_after_quality_filter_and_keeps_the_matching_download() {
        let row = |title: &str, category, hash: &str, seeds| {
            bay::parse(
                json!([{
                    "category":category, "name":title, "info_hash":hash.repeat(40),
                    "seeders":seeds, "imdb":"tt1234567", "size":seeds * 1000,
                }])
                .to_string()
                .as_bytes(),
                Some(category),
            )
            .unwrap()
            .remove(0)
        };
        let entries = [
            row("Example 2160p", 211, "a", 4),
            row("Example 1080p", 207, "b", 300),
            row("Example 4K HDR", 211, "c", 60),
        ];
        let list = |quality| {
            posters(
                Collection::PopularMovies,
                &entries,
                vec![0, 1, 2],
                quality,
                &HashMap::new(),
            )
        };
        let all = list(None);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].active, 1);
        assert_eq!(
            all[0].versions,
            [(Resolution::FourK, 2), (Resolution::FullHd, 1)]
        );
        let selection = HashMap::from([(entries[2].page.clone().unwrap(), 2)]);
        let i = posters(
            Collection::PopularMovies,
            &entries,
            vec![0, 1, 2],
            None,
            &selection,
        )[0]
        .active;
        assert!(entries[i].target.contains(&"c".repeat(40)));
        assert_eq!(entries[i].size, Some(60_000));
        assert_eq!(entries[i].seeders, Some(60));
        assert_eq!(list(Some(Resolution::FourK))[0].active, 2);
        assert!(list(Some(Resolution::Hd)).is_empty());
        let shows = [
            row("Show.S01E02.1080p", 208, "a", 500),
            row("Show.S01E03.2160p", 212, "b", 120),
            row("Show s01e02 4K", 212, "c", 22),
        ];
        let tv = posters(
            Collection::PopularShows,
            &shows,
            vec![0, 1, 2],
            None,
            &HashMap::new(),
        );
        assert_eq!(tv.len(), 1);
        assert_eq!(tv[0].versions[0], (Resolution::FourK, 2));
        assert_eq!(episode("Show S01 2160p"), None);
    }

    #[test]
    fn late_chart_cannot_replace_a_selected_episode_or_download() {
        let rows = json!([
            {"name":"Show.S01E02.1080p","seeders":110,"info_hash":"a".repeat(40)},
            {"name":"Show.S01E02.720p","seeders":35,"info_hash":"b".repeat(40)},
            {"name":"Show.S01E03.2160p","seeders":400,"info_hash":"c".repeat(40)},
            {"name":"Show.S01E02.2160p","seeders":210,"info_hash":"d".repeat(40)},
            {"name":"Show.S01E02.720p","seeders":130,"info_hash":"e".repeat(40)}
        ]);
        let entries: Vec<_> = rows
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let mut item = row.clone();
                let category = if i < 2 { 208 } else { 212 };
                item["category"] = category.into();
                item["imdb"] = "tt1234567".into();
                bay::parse(json!([item]).to_string().as_bytes(), Some(category))
                    .unwrap()
                    .remove(0)
            })
            .collect();
        let selected = HashMap::from([(entries[1].page.clone().unwrap(), 1)]);
        let list = |indices| {
            posters(Collection::PopularShows, &entries, indices, None, &selected).remove(0)
        };
        assert_eq!(list(vec![0, 1]).active, 1);
        let merged = list(vec![0, 1, 2, 3, 4]);
        assert_eq!(merged.active, 1);
        assert!(entries[merged.active].target.contains(&"b".repeat(40)));
        assert_eq!(
            merged.versions,
            [
                (Resolution::FourK, 3),
                (Resolution::FullHd, 0),
                (Resolution::Hd, 1)
            ]
        );
        assert_eq!(list(vec![2, 3]).active, 2);
    }

    #[test]
    fn open_shorts_offer_verified_formats_without_duplicate_posters() {
        let entries = FeedSource::OpenFilms.load("").unwrap();
        let list = |quality| {
            posters(
                Collection::OpenFilms,
                &entries,
                (0..entries.len()).collect(),
                quality,
                &HashMap::new(),
            )
        };
        assert_eq!(list(None).len(), 12);
        let uhd = list(Some(Resolution::FourK));
        assert_eq!(uhd.len(), 3);
        assert_eq!(entries[uhd[0].active].title, "Charge");
        assert!(entries[uhd[0].active].target.ends_with("-1608.mp4"));
        assert!(entries[uhd[1].active].target.ends_with(".mov.zip"));
        assert!(entries[uhd[2].active].target.ends_with(".mp4.zip"));
        for poster in list(None) {
            assert!(
                poster
                    .versions
                    .iter()
                    .all(|&(_, i)| entries[i].page == entries[poster.active].page)
            );
        }
    }
}
