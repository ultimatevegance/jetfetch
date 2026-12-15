use super::*;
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
    error: Option<String>,
    request: Option<Arc<AtomicBool>>,
}

impl Media {
    pub fn new(directory: PathBuf, window: &mut Window, cx: &mut Context<Downloader>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("video_hint")));
        cx.subscribe(&input, |app, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                app.media.cancel();
                app.media.preview = None;
                app.media.error = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } if app.panel.is_none() => app.analyze(cx),
            _ => (),
        })
        .detach();
        Self {
            input,
            directory,
            preview: None,
            quality: Default::default(),
            error: None,
            request: None,
        }
    }
    fn cancel(&mut self) {
        if let Some(flag) = self.request.take() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Downloader {
    pub(super) fn analyze(&mut self, cx: &mut Context<Self>) {
        let raw = self.media.input.read(cx).value().to_string();
        self.media.cancel();
        self.media.preview = None;
        self.media.error = None;
        let flag = Arc::new(AtomicBool::new(false));
        self.media.request = Some(flag.clone());
        let request = flag.clone();
        let task = cx
            .background_executor()
            .spawn(async move { video::inspect(&raw, &request) });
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

    pub(super) fn add_media(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.media.preview.as_ref() else {
            return;
        };
        if self.submitting {
            return;
        }
        let quality = self.media.quality;
        self.submitting = true;
        self.send(
            Command::Add(Batch {
                links: item.url.clone(),
                name: quality.filename(&item.title),
                checksum: String::new(),
                directory: self.media.directory.clone(),
                paused: false,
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
                clickable("extractors", t("vid_formats"))
                    .gap_1()
                    .child(text(t("vid_formats"), 13., p.blue))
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
                pill("analyze", t("analyze"), p, true)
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
            let duration = item
                .duration
                .map(|n| format!("{}:{:02}:{:02}", n / 3600, (n / 60) % 60, n % 60))
                .unwrap_or_else(|| t("vid_unknown").into());
            let size = item
                .size
                .map(|n| format!("  ·  ≈ {}", bytes(n)))
                .unwrap_or_default();
            let meta = format!(
                "{}  ·  {}  ·  {duration}{size}",
                item.extractor,
                item.streams.join(" + ")
            );
            let mut layout = card(p)
                .p(px(if compact { 17. } else { 23. }))
                .gap(px(19.))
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
                                .child(icon(Icon::CirclePlay, 28., p.blue)),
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
                            text(media.quality.filename(&item.title), 14., p.dim)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .child(
                            pill("save-media", t("start"), p, true)
                                .child(icon(Icon::ArrowDownToLine, 16., rgb(0xffffff)))
                                .child(t("start"))
                                .on_click(cx.listener(|app, _, _, cx| app.add_media(cx))),
                        ),
                )
        } else {
            col()
                .w_full()
                .items_center()
                .gap_3()
                .pt(px(if compact { 45. } else { 74. }))
                .child(
                    center()
                        .size(px(68.))
                        .rounded(px(23.))
                        .bg(p.tint)
                        .child(icon(Icon::Clapperboard, 32., p.blue)),
                )
                .child(
                    text(if busy { t("analyzing") } else { t("vid_sub") }, 19., p.ink)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .when(media.error.is_none() && !busy, |s| {
                    s.child(text(t("vid_intro"), 14., p.muted).text_center())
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
