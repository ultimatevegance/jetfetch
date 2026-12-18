use super::*;
use crate::worker::BulkAction;
use std::collections::HashSet;

pub(super) fn button(
    id: &'static str,
    label: &'static str,
    glyph: Icon,
    color: Rgba,
    p: Palette,
) -> Stateful<Div> {
    clickable(id, label)
        .h(px(30.))
        .px_2()
        .gap_1()
        .rounded_lg()
        .hover(move |s| s.bg(p.hover))
        .child(icon(glyph, 15., color))
        .child(text(label, 13., color))
}

impl Downloader {
    // Resolve IDs against the current snapshot at click time. The cached row
    // offsets from the last render may already refer to different downloads.
    fn matching_transfers(&self, cx: &Context<Self>) -> Rc<Vec<usize>> {
        self.index.visible(
            &self.library.tasks,
            self.filter,
            self.sort,
            self.search.read(cx).value().trim().to_lowercase(),
        )
    }

    fn selected_ids(&self, eligible: impl Fn(Status) -> bool, cx: &Context<Self>) -> HashSet<Uuid> {
        if !self.selecting {
            return HashSet::new();
        }
        self.matching_transfers(cx)
            .iter()
            .map(|&i| &self.library.tasks[i])
            .filter(|task| self.selected.contains(&task.id) && eligible(task.status))
            .map(|task| task.id)
            .collect()
    }

    pub(super) fn selection_bar(
        &self,
        indices: &[usize],
        p: Palette,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let mut counts = [0usize; 5];
        let mut count = 0;
        for &i in indices {
            if count == self.selected.len() {
                break;
            }
            let task = &self.library.tasks[i];
            if self.selected.contains(&task.id) {
                counts[task.status as usize] += 1;
                count += 1;
            }
        }
        let all = count == indices.len();
        let (label, check) = if all {
            (t("bt_none"), Icon::SquareCheck)
        } else {
            (t("select_all"), Icon::Square)
        };
        let bar = row()
            .w_full()
            .child(
                button("toggle-all", label, check, p.blue, p).on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.selected.clear();
                        if !all && app.selecting {
                            let rows = app.matching_transfers(cx);
                            app.selected
                                .extend(rows.iter().map(|&i| app.library.tasks[i].id));
                        }
                        cx.notify();
                    },
                )),
            )
            .child(
                text(format!("{count} / {}", indices.len()), 13., p.dim)
                    .ml_1()
                    .truncate(),
            )
            .child(spacer());
        let has = |status: Status| counts[status as usize] > 0;
        let bulk = |id, label, glyph, eligible: fn(Status) -> bool, action: fn() -> BulkAction| {
            button(id, label, glyph, p.dim, p).on_click(cx.listener(move |app, _, _, cx| {
                let ids = app.selected_ids(eligible, cx);
                if !ids.is_empty() {
                    app.send(Command::Bulk(action(), ids), cx);
                    app.selected.clear();
                    app.selecting = false;
                    cx.notify();
                }
            }))
        };
        bar.when(has(Status::Active) || has(Status::Queued), |s| {
            s.child(bulk(
                "pause-selected",
                t("pause"),
                Icon::Pause,
                Status::pending,
                || BulkAction::Pause,
            ))
        })
        .when(has(Status::Paused), |s| {
            s.child(bulk(
                "resume-selected",
                t("resume"),
                Icon::Play,
                |s| s == Status::Paused,
                || BulkAction::Resume,
            ))
        })
        .when(has(Status::Failed), |s| {
            s.child(bulk(
                "retry-selected",
                t("retry"),
                Icon::RotateCw,
                |s| s == Status::Failed,
                || BulkAction::Retry,
            ))
        })
        .when(
            has(Status::Queued) || has(Status::Paused) || has(Status::Failed),
            |s| {
                let schedule = if compact {
                    tool("schedule-selected", t("schedule"), Icon::Clock, p)
                } else {
                    button("schedule-selected", t("schedule"), Icon::Clock, p.dim, p)
                };
                s.child(schedule.on_click(cx.listener(|app, _, w, cx| {
                    app.selected = app.selected_ids(|_| true, cx);
                    if !app.selected.is_empty() {
                        app.show(Panel::Schedule, w, cx);
                    }
                })))
            },
        )
        .when(count > 0, |s| {
            s.child(
                button("remove-selected", t("remove"), Icon::Trash, p.red, p).on_click(
                    cx.listener(|app, _, w, cx| {
                        app.selected = app.selected_ids(|_| true, cx);
                        if !app.selected.is_empty() {
                            app.show(Panel::RemoveSelected, w, cx);
                        }
                    }),
                ),
            )
        })
        .child(
            clickable("cancel-selection", t("cancel"))
                .h(px(30.))
                .px_2()
                .rounded_lg()
                .hover(move |s| s.bg(p.hover))
                .when(compact, |s| s.child(icon(Icon::X, 16., p.dim)))
                .when(!compact, |s| s.child(text(t("cancel"), 13., p.dim)))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.selected.clear();
                    app.selecting = false;
                    cx.notify();
                })),
        )
    }
}
