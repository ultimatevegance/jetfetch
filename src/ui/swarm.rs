use super::*;
use crate::torrent::{PeerTask, Torrent, bit};
use std::sync::Arc;

impl Downloader {
    pub(super) fn torrent_form(&self, meta: &Torrent, p: Palette, cx: &Context<Self>) -> Div {
        let selected = meta.files.iter().filter(|f| f.selected).count();
        let total: u64 = meta
            .files
            .iter()
            .filter(|f| f.selected)
            .map(|f| f.length)
            .sum();
        let all = selected == meta.files.len();
        let view = cx.entity();
        col()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .child(icon(Icon::FileStack, 20., p.blue))
                    .child(
                        text(meta.name.clone(), 15., p.ink)
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        tool("clear-torrent", t("close"), Icon::X, p).on_click(cx.listener(
                            |app, _, _, cx| {
                                app.torrent = None;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(
                row()
                    .child(text(
                        format!(
                            "{}  {selected}/{}  ·  {}",
                            t("bt_files"),
                            meta.files.len(),
                            bytes(total)
                        ),
                        13.,
                        p.dim,
                    ))
                    .child(spacer())
                    .child(
                        clickable("select-files", t("bt_all"))
                            .child(text(
                                if all { t("bt_none") } else { t("bt_all") },
                                13.,
                                p.blue,
                            ))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(meta) = app.torrent.as_mut() {
                                    for f in &mut Arc::make_mut(meta).files {
                                        f.selected = !all;
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                uniform_list("torrent-picker", meta.files.len(), move |range, _, cx| {
                    view.update(cx, |app, cx| {
                        let Some(meta) = &app.torrent else {
                            return Vec::new();
                        };
                        range
                            .filter_map(|i| {
                                let f = meta.files.get(i)?;
                                Some(
                                    clickable(("torrent-file", i), f.path.display().to_string())
                                        .w_full()
                                        .h(px(32.))
                                        .px_2()
                                        .gap_2()
                                        .hover(move |s| s.bg(p.hover))
                                        .child(icon(
                                            if f.selected {
                                                Icon::SquareCheck
                                            } else {
                                                Icon::Square
                                            },
                                            17.,
                                            if f.selected { p.blue } else { p.muted },
                                        ))
                                        .child(
                                            text(f.path.display().to_string(), 13., p.dim)
                                                .flex_1()
                                                .truncate(),
                                        )
                                        .child(text(bytes(f.length), 12., p.muted))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            if let Some(meta) = &mut app.torrent {
                                                let f = &mut Arc::make_mut(meta).files[i];
                                                f.selected = !f.selected;
                                            }
                                            cx.notify();
                                        })),
                                )
                            })
                            .collect()
                    })
                })
                .h(px(164.))
                .bg(p.subtle)
                .rounded_lg(),
            )
    }

    pub(super) fn torrent_page(
        &self,
        task: &Download,
        p: Palette,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let id = task.id;
        let peer = task.peer.as_ref().expect("torrent page");
        let live = task.status == Status::Active;
        let done = task.status == Status::Complete;
        let view = cx.entity();
        let status = if live && !peer.ready {
            t("bt_meta")
        } else {
            task.status.label()
        };
        let mut stats = row().gap_4();
        for (title, value, color) in [
            (t("speed"), rate(task.speed), p.blue),
            (
                t("upload"),
                rate(if live { task.upload } else { 0 }),
                p.green,
            ),
            (
                t("bt_peers"),
                if live {
                    peer.live.peers.to_string()
                } else {
                    "—".into()
                },
                p.ink,
            ),
            (
                t("seeds"),
                if live {
                    peer.live.seeds.to_string()
                } else {
                    "—".into()
                },
                p.ink,
            ),
            (t("uploaded"), bytes(peer.uploaded), p.dim),
        ] {
            stats = stats.child(
                col()
                    .flex_1()
                    .gap_1()
                    .child(text(title, 12., p.muted))
                    .child(
                        text(value, if compact { 14. } else { 16. }, color)
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            );
        }
        let mut buttons = row()
            .gap_2()
            .child(
                tool("return", t("back"), Icon::ArrowLeft, p)
                    .on_click(cx.listener(|app, _, _, cx| app.inspect(None, cx))),
            )
            .child(text(t("torrent_detail"), 18., p.ink).font_weight(FontWeight::SEMIBOLD))
            .child(spacer());
        if !done {
            let pending = task.status.pending();
            let action = if pending {
                t("pause")
            } else if task.status == Status::Failed {
                t("retry")
            } else {
                t("resume")
            };
            buttons = buttons.child(pill("toggle-peer", action, p, true).child(action).on_click(
                cx.listener(move |app, _, _, cx| {
                    app.send(
                        if pending {
                            Command::Pause(Some(id))
                        } else {
                            Command::Resume(Some(id))
                        },
                        cx,
                    )
                }),
            ));
        } else {
            let path = task.path();
            buttons = buttons.child(
                tool("reveal-peer", t("reveal"), Icon::FolderOpen, p)
                    .on_click(move |_, _, cx| cx.reveal_path(&path)),
            );
        }
        let url = task.url.clone();
        buttons = buttons
            .child(
                tool("copy-peer", t("copy_url"), Icon::Link, p).on_click(cx.listener(
                    move |app, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                        app.message(t("copied"), cx);
                    },
                )),
            )
            .child(
                tool("remove-peer", t("remove"), Icon::Trash, p)
                    .on_click(cx.listener(move |app, _, w, cx| app.show(Panel::Remove(id), w, cx))),
            );
        let heading = card(p)
            .p_4()
            .gap_3()
            .flex_shrink_0()
            .child(
                row()
                    .gap_3()
                    .child(icon(Icon::Boxes, 24., p.blue))
                    .child(
                        text(task.name.clone(), 18., p.ink)
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(text(status, 13., p.status(task.status))),
            )
            .child(
                row()
                    .gap_2()
                    .child(text(
                        format!("{} / {}", bytes(task.done), bytes(task.total)),
                        12.,
                        p.dim,
                    ))
                    .child(
                        div().flex_1().h(px(6.)).rounded_full().bg(p.subtle).child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(p.blue)
                                .w(relative(task.fraction())),
                        ),
                    )
                    .child(text(format!("{:.1}%", 100. * task.fraction()), 13., p.blue)),
            )
            .child(stats)
            .when_some(task.error.clone(), |s, error| {
                s.child(text(error, 13., p.red))
            });
        let files = uniform_list(
            "torrent-files",
            peer.manifest.files.len(),
            move |range, _, cx| {
                view.read(cx)
                    .library
                    .tasks
                    .iter()
                    .find(|d| d.id == id)
                    .and_then(|d| d.peer.as_ref())
                    .map(|peer| {
                        range
                            .filter_map(|i| {
                                let (name, len) = peer.manifest.files.get(i)?;
                                let selected = peer.selected.is_empty()
                                    || peer.selected.binary_search(&(i + 1)).is_ok();
                                let n = if done && selected {
                                    *len
                                } else {
                                    peer.live.file_bytes.get(i).copied().unwrap_or_default()
                                };
                                let f = (n as f32 / (*len).max(1) as f32).min(1.);
                                Some(
                                    row()
                                        .h(px(33.))
                                        .gap_3()
                                        .child(icon(Icon::File, 15., p.muted))
                                        .child(text(name.clone(), 13., p.dim).flex_1().truncate())
                                        .child(text(bytes(*len), 12., p.muted))
                                        .child(
                                            div()
                                                .w(px(90.))
                                                .h(px(5.))
                                                .bg(p.subtle)
                                                .rounded_full()
                                                .child(
                                                    div()
                                                        .w(relative(f))
                                                        .h_full()
                                                        .rounded_full()
                                                        .bg(p.green),
                                                ),
                                        )
                                        .child(
                                            text(
                                                if selected {
                                                    format!("{:.0}%", f * 100.)
                                                } else {
                                                    t("bt_deselect").into()
                                                },
                                                12.,
                                                p.dim,
                                            )
                                            .w(px(56.)),
                                        ),
                                )
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            },
        )
        .flex_1()
        .min_h_0();
        col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.main)
            .p(px(if compact { 15. } else { 23. }))
            .gap(px(13.))
            .child(buttons)
            .child(heading)
            .child(piece_grid(peer, live, p, compact))
            .child(
                card(p)
                    .p_4()
                    .flex_1()
                    .min_h_0()
                    .gap_1()
                    .child(
                        row()
                            .child(
                                text(
                                    format!("{}  ·  {}", t("files"), peer.manifest.files.len()),
                                    14.,
                                    p.ink,
                                )
                                .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(spacer())
                            .child(text(format!("BTIH   {}", peer.hash), 11., p.muted)),
                    )
                    .child(files),
            )
    }
}

fn piece_grid(peer: &PeerTask, live: bool, p: Palette, compact: bool) -> Div {
    let count = peer.manifest.count;
    let cols = if compact { 44 } else { 54 };
    let group = count.div_ceil(cols * 7).max(1);
    let colors = [p.hover, rgb(0x5170ed), rgb(0x1ac0cf), rgb(0x20c986)];
    let mut grid = col().gap(px(3.));
    for y in 0..7 {
        let mut line = row().gap(px(3.));
        for x in 0..cols {
            let start = (y * cols + x) * group;
            if start >= count {
                line = line.child(spacer());
                continue;
            }
            let end = count.min(start + group);
            let local = (start..end).filter(|i| bit(&peer.bitfield, *i)).count();
            let copies = if live {
                (start..end)
                    .filter(|i| !bit(&peer.bitfield, *i))
                    .map(|i| peer.live.copies.get(i).copied().unwrap_or(0))
                    .min()
                    .unwrap_or(0)
            } else {
                0
            };
            let level = if local == end - start {
                3
            } else if copies >= 3 {
                2
            } else if copies > 0 {
                1
            } else {
                0
            };
            let range = if group == 1 {
                (start + 1).to_string()
            } else {
                format!("{}–{end}", start + 1)
            };
            let tooltip = format!(
                "{} {range}  ·  {} {local}/{}  ·  {} {copies}",
                t("piece"),
                t("local"),
                end - start,
                t("copies")
            );
            line = line.child(
                div()
                    .id(("piece", start))
                    .h(px(if compact { 9. } else { 11. }))
                    .rounded(px(2.6))
                    .flex_1()
                    .bg(colors[level])
                    .hover(move |s| s.border_1().border_color(p.ink))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(w, cx)
                    }),
            );
        }
        grid = grid.child(line);
        if (y + 1) * cols * group >= count {
            break;
        }
    }
    let mut legend = row().gap(px(11.));
    for (color, key) in colors
        .into_iter()
        .zip(["unknown", "available", "abundant", "local"])
    {
        legend = legend.child(
            row()
                .gap_1()
                .child(div().size(px(9.)).rounded(px(2.)).bg(color))
                .child(text(t(key), 11., p.muted)),
        );
    }
    card(p)
        .p_4()
        .gap(px(10.))
        .flex_shrink_0()
        .child(
            row()
                .child(text(t("piece_health"), 15., p.ink).font_weight(FontWeight::SEMIBOLD))
                .child(spacer())
                .child(text(
                    format!("{count} × {}", bytes(peer.manifest.piece_size)),
                    12.,
                    p.muted,
                )),
        )
        .when(count == 0, |s| s.child(text(t("bt_private"), 13., p.dim)))
        .when(count > 0, |s| {
            s.child(grid).child(
                legend
                    .child(spacer())
                    .when(!compact, |s| s.child(text(t("bt_scope"), 11., p.muted))),
            )
        })
}
