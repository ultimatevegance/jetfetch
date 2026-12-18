use super::*;
use crate::runtime::{self, Paths};
use crate::video::{self, Preview, Quality};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct Media {
    pub input: Entity<InputState>,
    pub directory: PathBuf,
    pub preview: Option<Preview>,
    quality: Quality,
    playlist: bool,
    caption: Option<String>,
    error: Option<String>,
    request: Option<Arc<AtomicBool>>,
    tools: Option<Paths>,
    installing: Option<Arc<AtomicBool>>,
    progress: u32,
}

impl Media {
    pub fn new(directory: PathBuf, window: &mut Window, cx: &mut Context<Downloader>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("video_hint")));
        cx.subscribe(&input, |app, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                app.media.reset();
                cx.notify();
            }
            InputEvent::PressEnter { .. } if app.panel.is_none() => app.analyze(cx),
            _ => (),
        })
        .detach();
        Self {
            tools: None,
            installing: None,
            progress: 0,
            input,
            directory,
            preview: None,
            quality: Default::default(),
            playlist: false,
            caption: None,
            error: None,
            request: None,
        }
    }
    pub(super) fn set_playlist(&mut self, on: bool) {
        self.playlist = on;
        self.reset();
    }
    fn reset(&mut self) {
        self.cancel();
        self.preview = None;
        self.error = None;
        self.caption = None;
    }
    fn cancel(&mut self) {
        if let Some(flag) = self.request.take() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        if let Some(flag) = self.installing.take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.cancel();
    }
}

impl Downloader {
    pub(super) fn check_tools(&mut self, cx: &mut Context<Self>) {
        if self.media.installing.is_some() {
            return;
        }
        let task = cx.background_executor().spawn(async { Paths::discover() });
        cx.spawn(async move |view, cx| {
            let paths = task.await;
            let _ = view.update(cx, move |app, cx| {
                if app.media.installing.is_none() {
                    app.media.tools = Some(paths);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn install_tools(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = &self.media.installing {
            flag.store(true, Ordering::Relaxed);
            return;
        }
        let Some(paths) = self.media.tools.as_ref() else {
            return;
        };
        let packages = paths.missing();
        if packages.is_empty() {
            return;
        }
        let flag = Arc::new(AtomicBool::new(false));
        self.media.installing = Some(flag.clone());
        self.media.cancel();
        self.media.error = None;
        self.media.progress = 0;
        let (tx, rx) = async_channel::unbounded();
        let proxy = self.library.settings.proxy.clone();
        let task = cx.background_executor().spawn(async move {
            let result = runtime::install(&packages, &flag, &proxy, |percent| {
                let _ = tx.try_send(percent);
            });
            (result, Paths::discover(), flag.load(Ordering::Relaxed))
        });
        cx.spawn(async move |view, cx| {
            while let Ok(percent) = rx.recv().await {
                if view
                    .update(cx, |app, cx| {
                        app.media.progress = percent;
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let (result, paths, cancelled) = task.await;
            let _ = view.update(cx, move |app, cx| {
                app.media.tools = Some(paths);
                app.media.installing = None;
                if !cancelled {
                    match result {
                        Ok(()) => app.message(t("tool_installed"), cx),
                        Err(err) => app.media.error = Some(err.to_string()),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn tool_setup(&self, p: Palette, cx: &Context<Self>) -> Div {
        let Some(paths) = &self.media.tools else {
            return div();
        };
        let packages = paths.missing();
        if packages.is_empty() && paths.ffmpeg {
            return div();
        }
        let size = packages.iter().map(|p| p.size_mib).sum::<u32>();
        let installing = self.media.installing.is_some();
        let action = if installing {
            t("cancel")
        } else if paths.extractor.is_some() {
            t("tool_support")
        } else {
            t("tool_setup")
        };
        let names = packages
            .iter()
            .map(|pkg| format!("{} {}", pkg.name, pkg.version))
            .collect::<Vec<_>>()
            .join("  +  ");
        let title = if installing {
            format!("{}  {}%", t("tool_fetch"), self.media.progress)
        } else if !paths.ffmpeg {
            "FFmpeg  +  ffprobe".to_string()
        } else {
            format!("{names}  ·  ≈ {size} MiB")
        };
        let detail = if !paths.ffmpeg {
            t("video_ffmpeg")
        } else if paths.extractor.is_some() {
            t("tool_deno")
        } else {
            t("tool_explain")
        };
        card(p)
            .mx_1()
            .mt_4()
            .p_4()
            .gap_3()
            .flex_shrink_0()
            .child(
                row()
                    .gap_3()
                    .child(
                        center()
                            .size(px(38.))
                            .rounded(px(12.))
                            .bg(p.tint)
                            .child(icon(Icon::Package, 19., p.blue)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(text(title, 14., p.ink).font_weight(FontWeight::SEMIBOLD))
                            .child(text(detail, 12., p.muted)),
                    )
                    .when(!installing, |s| {
                        s.child(
                            tool("check-media", t("tool_refresh"), Icon::RefreshCw, p).on_click(
                                cx.listener(|app, _, _, cx| {
                                    app.media.error = None;
                                    app.check_tools(cx);
                                }),
                            ),
                        )
                    })
                    .when(paths.ffmpeg && !packages.is_empty(), |s| {
                        s.child(
                            pill("install-tools", action, p, !installing)
                                .child(action)
                                .on_click(cx.listener(|app, _, _, cx| app.install_tools(cx))),
                        )
                    }),
            )
            .when(installing, |s| {
                s.child(
                    div().h(px(4.)).bg(p.subtle).rounded_full().child(
                        div()
                            .bg(p.blue)
                            .rounded_full()
                            .h_full()
                            .w(relative(self.media.progress as f32 / 100.)),
                    ),
                )
            })
    }
    pub(super) fn analyze(&mut self, cx: &mut Context<Self>) {
        if self.media.installing.is_some() {
            return;
        }
        let raw = self.media.input.read(cx).value().to_string();
        self.media.reset();
        let playlist = self.media.playlist;
        let flag = Arc::new(AtomicBool::new(false));
        self.media.request = Some(flag.clone());
        let request = flag.clone();
        let proxy = self.library.settings.proxy.clone();
        let task = cx
            .background_executor()
            .spawn(async move { video::inspect(&raw, playlist, &request, &proxy) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            if flag.load(Ordering::Relaxed) {
                return;
            }
            let _ = view.update(cx, move |app, cx| {
                app.media.request = None;
                match result {
                    Ok(preview) => {
                        app.media.quality = preview.choices[0];
                        app.media.preview = Some(preview);
                    }
                    Err(error) => app.media.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn add_media(&mut self, scheduled_at: Option<u64>, cx: &mut Context<Self>) {
        let Some(item) = self.media.preview.as_ref() else {
            return;
        };
        if self.submitting {
            return;
        }
        let quality = self.media.quality;
        let list = !item.clips.is_empty();
        let clips: Vec<_> = item
            .clips
            .iter()
            .filter(|clip| clip.selected)
            .cloned()
            .collect();
        if list && clips.is_empty() {
            if self.panel.is_some() {
                self.error = Some(t("clips_select").into());
            } else {
                self.message(t("clips_select"), cx);
            }
            return;
        }
        self.submitting = true;
        self.send(
            Command::Add(Batch {
                links: if list {
                    String::new()
                } else {
                    item.url.clone()
                },
                name: if list {
                    String::new()
                } else {
                    quality.filename(&item.title)
                },
                clips,
                captions: if quality.extension() == "mp4" {
                    self.media.caption.clone()
                } else {
                    None
                },
                checksum: String::new(),
                directory: self.media.directory.clone(),
                paused: false,
                scheduled_at,
                mirrors: false,
                torrent: None,
                video: Some(quality),
            }),
            cx,
        );
    }

    pub(super) fn media_page(&self, p: Palette, compact: bool, cx: &Context<Self>) -> Div {
        let media = &self.media;
        let busy = media.request.is_some();
        let header = row()
            .h(px(82.))
            .flex_shrink_0()
            .gap_3()
            .child(
                drag_bar()
                    .flex()
                    .items_center()
                    .flex_1()
                    .h_full()
                    .child(text(t("video_name"), 25., p.ink).font_weight(FontWeight::BOLD)),
            )
            .child(
                segments(p).children(
                    [(false, "single_clip"), (true, "playlist")]
                        .into_iter()
                        .map(|(list, key)| {
                            segment(key, t(key), list == media.playlist, p).on_click(cx.listener(
                                move |app, _, w, cx| {
                                    if app.media.playlist != list {
                                        app.media.set_playlist(list);
                                        app.media.input.update(cx, |s, cx| s.focus(w, cx));
                                        cx.notify();
                                    }
                                },
                            ))
                        }),
                ),
            )
            .child(
                clickable("extractors", t("vid_formats"))
                    .gap_1()
                    .when(!compact, |s| s.child(text(t("vid_formats"), 13., p.blue)))
                    .child(icon(Icon::ExternalLink, 14., p.blue))
                    .on_click(|_, _, cx| {
                        cx.open_url(
                            "https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md",
                        )
                    }),
            );
        let input = row()
            .gap_3()
            .h(px(54.))
            .flex_shrink_0()
            .px_2()
            .pl_4()
            .bg(p.card)
            .rounded(px(18.))
            .border_1()
            .border_color(p.edge)
            .child(icon(Icon::Link, 19., p.muted))
            .child(
                div().min_w_0().flex_1().child(
                    Input::new(&media.input)
                        .appearance(false)
                        .cleanable(true)
                        .aria_label(t("vid_keys"))
                        .text_size(px(14.)),
                ),
            )
            .child(
                tool("paste-media", t("paste"), Icon::Clipboard, p).on_click(cx.listener(
                    |app, _, w, cx| {
                        if let Some(s) = cx.read_from_clipboard().and_then(|s| s.text()) {
                            app.media.input.update(cx, |input, cx| {
                                input.set_value(s.trim().to_string(), w, cx)
                            });
                        }
                    },
                )),
            )
            .child(
                pill(
                    "analyze",
                    if busy { t("cancel") } else { t("analyze") },
                    p,
                    true,
                )
                .child(if busy { t("cancel") } else { t("analyze") })
                .on_click(cx.listener(|app, _, _, cx| {
                    if app.media.request.is_some() {
                        app.media.cancel();
                        cx.notify();
                    } else {
                        app.analyze(cx);
                    }
                })),
            );
        let body = if let Some(item) = &media.preview {
            let list = !item.clips.is_empty();
            let count = item.clips.iter().filter(|clip| clip.selected).count();
            let duration = item
                .duration
                .map(|n| format!("{}:{:02}:{:02}", n / 3600, (n / 60) % 60, n % 60))
                .unwrap_or_else(|| t("vid_unknown").into());
            let size = item
                .size
                .filter(|_| media.quality == Quality::Best)
                .map(|n| format!("  ·  ≈ {}", bytes(n)))
                .unwrap_or_default();
            let meta = if list {
                format!("{}  ·  {}", item.extractor, t("playlist_cap"))
            } else {
                format!(
                    "{}  ·  {}  ·  {duration}{size}",
                    item.extractor,
                    item.streams.join(" + ")
                )
            };
            let mut layout = card(p)
                .p(px(if compact { 17. } else { 23. }))
                .gap(px(if list { 12. } else { 19. }))
                .flex_shrink_0()
                .child(
                    row()
                        .gap_4()
                        .child(
                            center()
                                .w(px(77.))
                                .h(px(56.))
                                .bg(p.tint)
                                .rounded(px(13.))
                                .child(icon(
                                    if list {
                                        Icon::ListVideo
                                    } else {
                                        Icon::CirclePlay
                                    },
                                    28.,
                                    p.blue,
                                )),
                        )
                        .child(
                            col()
                                .min_w_0()
                                .flex_1()
                                .gap_1()
                                .child(
                                    text(item.title.clone(), 19., p.ink)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .truncate(),
                                )
                                .child(text(meta, 13., p.muted).truncate()),
                        ),
                );
            if list {
                let all = count == item.clips.len();
                let toggle = if all { t("bt_none") } else { t("select_all") };
                let selection = row()
                    .justify_between()
                    .child(text(
                        format!("{}  {count} / {}", t("clips_chosen"), item.clips.len()),
                        13.,
                        p.dim,
                    ))
                    .child(
                        clickable("clips-select", toggle)
                            .child(text(toggle, 13., p.blue))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(item) = &mut app.media.preview {
                                    for clip in &mut item.clips {
                                        clip.selected = !all;
                                    }
                                }
                                cx.notify();
                            })),
                    );
                let tracks = col()
                    .id("playlist-rows")
                    .bg(p.subtle)
                    .rounded(px(11.))
                    .max_h(px(132.))
                    .overflow_y_scroll()
                    .children(item.clips.iter().enumerate().map(|(i, clip)| {
                        clickable(("clip", i), clip.title.clone())
                            .gap_2()
                            .px_3()
                            .h(px(33.))
                            .w_full()
                            .hover(move |s| s.bg(p.hover))
                            .child(icon(
                                if clip.selected {
                                    Icon::SquareCheck
                                } else {
                                    Icon::Square
                                },
                                16.,
                                if clip.selected { p.blue } else { p.muted },
                            ))
                            .child(text(format!("{:02}", i + 1), 12., p.muted))
                            .child(
                                text(clip.title.clone(), 13., p.ink)
                                    .min_w_0()
                                    .flex_1()
                                    .truncate(),
                            )
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(clip) = app
                                    .media
                                    .preview
                                    .as_mut()
                                    .and_then(|item| item.clips.get_mut(i))
                                {
                                    clip.selected = !clip.selected;
                                }
                                cx.notify();
                            }))
                    }));
                layout = layout.child(selection).child(tracks);
            }
            for (sound, label) in [(false, t("vid_quality")), (true, t("vid_audio"))] {
                let mut group = row().gap_2().flex_wrap().flex_1().min_w_0();
                let mut show = false;
                for (i, q) in item.choices.iter().copied().enumerate() {
                    if matches!(q, Quality::Mp3 | Quality::M4a) != sound {
                        continue;
                    }
                    show = true;
                    let on = media.quality == q;
                    group = group.child(
                        clickable(("quality", i), q.label())
                            .px_3()
                            .h(px(34.))
                            .rounded(px(11.))
                            .gap_1()
                            .bg(if on { p.tint } else { p.subtle })
                            .border_1()
                            .border_color(if on { p.blue.alpha(0.55) } else { p.line })
                            .when(!on, |s| s.hover(move |s| s.bg(p.hover)))
                            .when(on, |s| s.child(icon(Icon::Check, 14., p.blue)))
                            .child(
                                text(q.label(), 13., if on { p.blue } else { p.dim })
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.media.quality = q;
                                cx.notify();
                            })),
                    );
                }
                if show {
                    layout = layout.child(
                        row()
                            .gap_2()
                            .child(text(label, 13., p.muted).w(px(106.)))
                            .child(group),
                    );
                }
            }
            if !item.captions.is_empty() && media.quality.extension() == "mp4" {
                let languages = segments(p)
                    .id("subtitle-options")
                    .flex_shrink(1.)
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .child(
                        segment("caption-off", t("caption_off"), media.caption.is_none(), p)
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.media.caption = None;
                                cx.notify();
                            })),
                    )
                    .children(item.captions.iter().enumerate().map(|(i, code)| {
                        let lang = code.clone();
                        segment(
                            ("caption", i),
                            lang.clone(),
                            media.caption.as_ref() == Some(code),
                            p,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.media.caption = Some(lang.clone());
                            cx.notify();
                        }))
                    }));
                layout = layout.child(
                    row()
                        .gap_2()
                        .child(text(t("subtitles"), 13., p.muted).w(px(106.)))
                        .child(languages),
                );
            }
            layout
                .child(div().h(px(1.)).bg(p.line))
                .child(
                    row()
                        .gap_2()
                        .child(text(t("folder"), 13., p.muted).w(px(106.)))
                        .child(
                            clickable("media-folder", t("folder"))
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .px_3()
                                .h(px(39.))
                                .bg(p.subtle)
                                .rounded(px(11.))
                                .child(icon(Icon::Folder, 15., p.blue))
                                .child(
                                    text(media.directory.display().to_string(), 13., p.dim)
                                        .flex_1()
                                        .min_w_0()
                                        .truncate(),
                                )
                                .child(icon(Icon::ChevronRight, 15., p.muted))
                                .on_click(cx.listener(|app, _, _, cx| app.choose_directory(cx))),
                        ),
                )
                .child(
                    row()
                        .gap_2()
                        .child(
                            text(
                                if list {
                                    format!(
                                        "{} {count}  ·  {}",
                                        t("clips_chosen"),
                                        media.quality.extension().to_ascii_uppercase()
                                    )
                                } else {
                                    media.quality.filename(&item.title)
                                },
                                14.,
                                p.dim,
                            )
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                        )
                        .child(
                            pill("schedule-media", t("schedule"), p, false)
                                .child(icon(Icon::Clock, 16., p.blue))
                                .child(t("schedule"))
                                .on_click(cx.listener(|app, _, w, cx| {
                                    app.show(Panel::ScheduleMedia, w, cx)
                                })),
                        )
                        .child(
                            pill("save-media", t("start"), p, true)
                                .child(icon(Icon::ArrowDownToLine, 16., rgb(0xffffff)))
                                .child(t("start"))
                                .on_click(cx.listener(|app, _, _, cx| app.add_media(None, cx))),
                        ),
                )
        } else {
            col()
                .w_full()
                .items_center()
                .gap_3()
                .pt(px(if compact { 10. } else { 32. }))
                .child(artwork(Art::Media, if compact { 176. } else { 224. }))
                .child(
                    text(
                        if busy {
                            t("analyzing")
                        } else if media.playlist {
                            t("playlist_prompt")
                        } else {
                            t("vid_sub")
                        },
                        19.,
                        p.ink,
                    )
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .when(media.error.is_none() && !busy, |s| {
                    s.child(
                        text(
                            if media.playlist {
                                t("playlist_intro")
                            } else {
                                t("vid_intro")
                            },
                            14.,
                            p.muted,
                        )
                        .text_center(),
                    )
                })
                .when_some(media.error.clone(), |s, e| {
                    s.child(text(e, 14., p.red).max_w(px(530.)).text_center())
                })
                .when(!busy, |s| {
                    s.child(
                        clickable("media-guide", t("vid_browse"))
                            .gap_1()
                            .child(text(t("vid_browse"), 13., p.blue))
                            .child(icon(Icon::ExternalLink, 14., p.blue))
                            .on_click(|_, _, cx| {
                                cx.open_url("https://github.com/ultimatevegance/jetfetch#video")
                            }),
                    )
                })
        };
        col()
            .flex_1()
            .h_full()
            .min_w_0()
            .px(px(if compact { 18. } else { 28. }))
            .bg(p.main)
            .child(header)
            .child(input)
            .child(self.tool_setup(p, cx))
            .child(
                col()
                    .id("media-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pt(px(18.))
                    .pb_4()
                    .child(body),
            )
            .child(text(t("vid_rights"), 12., p.muted).py_4())
    }
}
