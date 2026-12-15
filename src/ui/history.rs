use super::*;
use std::{cell::RefCell, collections::HashSet, rc::Rc};

struct Selection {
    matches: Rc<Vec<usize>>,
    since: u64,
    status: Option<Status>,
    rows: Vec<(usize, Uuid)>,
    completed: Vec<Uuid>,
    bytes: u64,
}

#[derive(Default)]
pub(super) struct History {
    days: u8,
    status: Option<Status>,
    pub clear: HashSet<Uuid>,
    selection: RefCell<Option<Rc<Selection>>>,
}

impl History {
    // A running download changes neither the order nor the totals of past
    // downloads. Invalidate when the queue, query or local date changes.
    fn select(&self, tasks: &[Download], matches: Rc<Vec<usize>>) -> Rc<Selection> {
        let since = crate::history::since(self.days);
        if let Some(last) = &*self.selection.borrow()
            && last.status == self.status
            && last.since == since
            && Rc::ptr_eq(&last.matches, &matches)
        {
            return last.clone();
        }
        let mut rows = Vec::new();
        let mut completed = Vec::new();
        let mut bytes = 0u64;
        for &i in matches.iter() {
            let task = &tasks[i];
            if task.history_time() < since || self.status.is_some_and(|s| s != task.status) {
                continue;
            }
            rows.push((i, task.id));
            if task.status == Status::Complete {
                completed.push(task.id);
                bytes = bytes.saturating_add(task.total);
            }
        }
        let selection = Rc::new(Selection {
            matches,
            since,
            status: self.status,
            rows,
            completed,
            bytes,
        });
        *self.selection.borrow_mut() = Some(selection.clone());
        selection
    }
}

impl Downloader {
    // Re-open a review form. The source could have changed or the link expired.
    pub(super) fn again(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self
            .library
            .tasks
            .iter()
            .find(|task| task.id == id && task.status == Status::Complete)
            .cloned()
        else {
            return;
        };
        if task.video.is_some() {
            self.close(window, cx);
            self.media.set_playlist(false);
            self.select(Filter::Media, window, cx);
            self.media
                .input
                .update(cx, |s, cx| s.set_value(task.url, window, cx));
            self.media.directory = task.directory;
            return;
        }
        self.show(Panel::New, window, cx);
        self.destination = task.directory;
        self.mirrors = !task.mirrors.is_empty();
        let links = std::iter::once(task.url)
            .chain(task.mirrors)
            .collect::<Vec<_>>()
            .join("\n");
        self.links
            .update(cx, |s, cx| s.set_value(links, window, cx));
        self.filename
            .update(cx, |s, cx| s.set_value(task.name, window, cx));
        self.checksum.update(cx, |s, cx| {
            s.set_value(task.sha256.unwrap_or_default(), window, cx)
        });
        cx.notify();
    }

    fn export_history(&mut self, ids: Vec<Uuid>, cx: &mut Context<Self>) {
        let suggested = format!("JetFetch-{}.csv", crate::model::today());
        let result = cx.prompt_for_new_path(&self.library.settings.directory, Some(&suggested));
        cx.spawn(async move |view, cx| {
            let path = result.await;
            let _ = view.update(cx, move |app, cx| match path {
                Ok(Ok(Some(path))) => app.send(Command::Export(ids, path), cx),
                Ok(Ok(None)) => (),
                _ => app.message(t("picker_error"), cx),
            });
        })
        .detach();
    }

    pub(super) fn history_page(&self, p: Palette, compact: bool, cx: &Context<Self>) -> Div {
        let tasks = &self.library.tasks;
        let query = self.search.read(cx).value().trim().to_lowercase();
        let scope = &self.history;
        let matches = self
            .index
            .visible(tasks, Filter::History, Sort::Recent, query.clone());
        let selection = scope.select(tasks, matches);
        let period = segments(p).children(
            [
                (0, "history_all"),
                (1, "history_today"),
                (7, "history_week"),
                (30, "history_month"),
            ]
            .into_iter()
            .map(|(days, label)| {
                segment(label, t(label), scope.days == days, p).on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.history.days = days;
                        cx.notify();
                    },
                ))
            }),
        );
        let outcome = segments(p).children(
            [
                (None, "history_result"),
                (Some(Status::Complete), "complete"),
                (Some(Status::Failed), "failed"),
            ]
            .into_iter()
            .map(|(state, label)| {
                segment(label, t(label), scope.status == state, p).on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.history.status = state;
                        cx.notify();
                    },
                ))
            }),
        );
        let base = col()
            .flex_1()
            .min_h_0()
            .gap_4()
            .child(row().gap_2().justify_between().child(period).child(outcome));
        if selection.rows.is_empty() {
            let no_record = scope.days == 0 && scope.status.is_none() && query.is_empty();
            return base.child(
                col()
                    .items_center()
                    .justify_center()
                    .flex_1()
                    .pb(px(70.))
                    .gap_3()
                    .child(
                        center()
                            .size(px(70.))
                            .rounded(px(23.))
                            .bg(p.tint)
                            .child(icon(Icon::Calendar, 32., p.blue)),
                    )
                    .child(
                        text(
                            if no_record {
                                t("history_empty")
                            } else {
                                t("no_results")
                            },
                            20.,
                            p.ink,
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .when(no_record, |s| {
                        s.child(text(t("history_hint"), 14., p.muted).text_center())
                    })
                    .when(!no_record, |s| {
                        s.child(
                            pill("reset-history", t("clear_filter"), p, false)
                                .child(t("clear_filter"))
                                .on_click(cx.listener(|app, _, w, cx| {
                                    app.history = History::default();
                                    app.select(Filter::History, w, cx);
                                })),
                        )
                    }),
            );
        }
        let export_rows = selection.clone();
        let clear_rows = selection.clone();
        let view = cx.entity();
        let can_clear = !selection.completed.is_empty();
        let toolbar = row()
            .px_4()
            .h(px(53.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(p.line)
            .gap_2()
            .child(
                text(
                    format!(
                        "{}  {}  ·  {}",
                        t("history_total"),
                        selection.rows.len(),
                        bytes(selection.bytes)
                    ),
                    13.,
                    p.dim,
                )
                .truncate()
                .flex_1(),
            )
            .child(
                clickable("export-history", t("history_export"))
                    .gap_2()
                    .rounded_lg()
                    .px_2()
                    .h(px(31.))
                    .hover(move |s| s.bg(p.hover))
                    .child(icon(Icon::FileDown, 16., p.blue))
                    .child(text(t("history_export"), 13., p.blue))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let ids = export_rows.rows.iter().map(|&(_, id)| id).collect();
                        app.export_history(ids, cx);
                    })),
            )
            .when(can_clear, |s| {
                s.child(
                    clickable("clear-history", t("history_clear"))
                        .gap_2()
                        .rounded_lg()
                        .px_2()
                        .h(px(31.))
                        .hover(move |s| s.bg(p.hover))
                        .child(icon(Icon::Trash, 15., p.dim))
                        .child(text(t("history_clear"), 13., p.dim))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.history.clear = clear_rows.completed.iter().copied().collect();
                            if !app.history.clear.is_empty() {
                                app.show(Panel::ClearHistory, window, cx);
                            }
                        })),
                )
            });
        base.child(
            card(p).flex_1().min_h_0().child(toolbar).child(
                uniform_list("history-rows", selection.rows.len(), move |range, _, cx| {
                    view.update(cx, |app, cx| {
                        range
                            .filter_map(|row| {
                                let (i, id) = selection.rows[row];
                                app.library.tasks.get(i).filter(|task| task.id == id)
                            })
                            .map(|task| app.task_row(task, p, compact, cx))
                            .collect()
                    })
                })
                .flex_1()
                .min_h_0(),
            ),
        )
    }
}
