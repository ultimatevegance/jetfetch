use super::*;
use crate::model::timestamp;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Start {
    Now,
    Paused,
    Scheduled,
}

impl Downloader {
    pub(super) fn set_time(&self, at: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let time = at.unwrap_or_else(|| timestamp() + 3600);
        let text = crate::history::display_time(time.div_ceil(60).saturating_mul(60));
        self.start_time
            .update(cx, |field, cx| field.set_value(text, window, cx));
    }

    pub(super) fn schedule_one(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = HashSet::from([id]);
        self.show(Panel::Schedule, window, cx);
    }

    pub(super) fn start_options(&self, p: Palette, cx: &Context<Self>) -> Div {
        let mut modes = segments(p);
        for (mode, key) in [
            (Start::Now, "start_now"),
            (Start::Paused, "later"),
            (Start::Scheduled, "schedule"),
        ] {
            if self.panel != Some(Panel::New) && mode == Start::Paused {
                continue;
            }
            modes = modes.child(
                segment(key, t(key), self.start == mode, p).on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.start = mode;
                        app.error = None;
                        cx.notify();
                    },
                )),
            );
        }
        col()
            .gap_2()
            .child(
                row()
                    .justify_between()
                    .child(dialogs::label(t("start_time"), p))
                    .child(modes),
            )
            .when(self.start == Start::Scheduled, |form| {
                let mut time = row().gap_2().child(
                    dialogs::field(&self.start_time, t("local_time"), p)
                        .flex_1()
                        .min_w_0(),
                );
                for (key, delay) in [("in_fifteen", 900), ("in_hour", 3600)] {
                    time = time.child(segment(key, t(key), false, p).on_click(cx.listener(
                        move |app, _, window, cx| {
                            app.set_time(Some(timestamp() + delay), window, cx);
                            app.error = None;
                            cx.notify();
                        },
                    )));
                }
                form.child(time)
                    .child(text(t("schedule_hint"), 12., p.muted))
            })
    }
}
