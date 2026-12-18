use super::*;
use std::ops::Range;

/// Keep an item offset, so resizing a responsive grid keeps the first item
/// from the old page somewhere on the new page.
#[derive(Clone, Copy)]
pub(super) struct Pages {
    count: usize,
    size: usize,
    index: usize,
}

impl Pages {
    pub(super) fn new(count: usize, size: usize, offset: usize) -> Self {
        Self {
            count,
            size,
            index: offset.min(count.saturating_sub(1)) / size,
        }
    }

    pub(super) fn len(self) -> usize {
        self.count.div_ceil(self.size)
    }

    pub(super) fn range(self) -> Range<usize> {
        let start = self.index * self.size;
        start..(start + self.size).min(self.count)
    }

    fn jump(self, value: &str) -> Option<usize> {
        let number = value.trim().parse::<usize>().ok()?;
        (1..=self.len())
            .contains(&number)
            .then(|| (number - 1) * self.size)
    }

    // At most seven slots, counting ellipses. Always expose both ends.
    fn numbers(self) -> Vec<Option<usize>> {
        let n = self.len();
        if n <= 7 {
            return (0..n).map(Some).collect();
        }
        let mut numbers = vec![Some(0)];
        if self.index <= 3 {
            numbers.extend((1..=4).map(Some));
            numbers.push(None);
        } else if self.index >= n - 4 {
            numbers.push(None);
            numbers.extend((n - 5..n - 1).map(Some));
        } else {
            numbers.push(None);
            numbers.extend((self.index - 1..=self.index + 1).map(Some));
            numbers.push(None);
        }
        numbers.push(Some(n - 1));
        numbers
    }
}

impl Downloader {
    fn turn_page(&mut self, offset: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.feeds.move_to(offset);
        self.feeds.jump.update(cx, |s, cx| s.set_value("", w, cx));
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn jump_page(&mut self, pages: Pages, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(offset) = pages.jump(&self.feeds.jump.read(cx).value()) {
            self.turn_page(offset, w, cx);
        } else {
            self.message(format!("{} 1–{}", t("page_range"), pages.len()), cx);
        }
    }

    pub(super) fn pager(&self, pages: Pages, p: Palette, cx: &Context<Self>) -> Div {
        let arrow = |id: &'static str, name, glyph, dest: Option<usize>| {
            if let Some(page) = dest {
                tool(id, name, glyph, p)
                    .rounded(px(10.))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.turn_page(page * pages.size, w, cx);
                    }))
                    .into_any_element()
            } else {
                center()
                    .size(px(32.))
                    .child(icon(glyph, 17., p.muted.alpha(0.36)))
                    .into_any_element()
            }
        };
        let mut controls = row().flex_shrink_0().gap(px(3.)).child(arrow(
            "prev-page",
            t("prev_page"),
            Icon::ChevronLeft,
            pages.index.checked_sub(1),
        ));
        for page in pages.numbers() {
            let Some(page) = page else {
                controls = controls.child(text("…", 13., p.muted).w(px(24.)).text_center());
                continue;
            };
            let current = page == pages.index;
            controls = controls.child(
                clickable(("page", page), format!("{} {}", t("page_number"), page + 1))
                    .size(px(31.))
                    .rounded(px(10.))
                    .aria_selected(current)
                    .when(current, |s| s.bg(rgb(0x006fee)))
                    .when(!current, |s| s.hover(move |s| s.bg(p.hover)))
                    .child(
                        text(
                            (page + 1).to_string(),
                            13.,
                            if current { rgb(0xffffff) } else { p.dim },
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.turn_page(page * pages.size, w, cx);
                    })),
            );
        }
        controls
            .child(arrow(
                "next-page",
                t("next_page"),
                Icon::ChevronRight,
                (pages.index + 1 < pages.len()).then_some(pages.index + 1),
            ))
            .when(pages.len() > 7, |s| {
                s.child(
                    row()
                        .ml_2()
                        .pl_2()
                        .h(px(32.))
                        .rounded(px(10.))
                        .bg(p.subtle)
                        .capture_key_down(cx.listener(move |app, event: &KeyDownEvent, w, cx| {
                            if event.keystroke.key == "enter" {
                                cx.stop_propagation();
                                app.jump_page(pages, w, cx);
                            }
                        }))
                        .child(
                            div().w(px(33.)).child(
                                Input::new(&self.feeds.jump)
                                    .aria_label(t("page_number"))
                                    .appearance(false)
                                    .text_size(px(13.)),
                            ),
                        )
                        .child(
                            clickable("jump-page", t("jump_page"))
                                .h_full()
                                .px_2()
                                .rounded(px(10.))
                                .hover(move |s| s.bg(p.hover))
                                .child(
                                    text(t("jump_page"), 12., p.blue)
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .on_click(
                                    cx.listener(move |app, _, w, cx| app.jump_page(pages, w, cx)),
                                ),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::Pages;

    #[test]
    fn ranges_cover_each_result_exactly_once_and_keep_resize_anchor() {
        for count in [0, 1, 12, 25, 27, 50, 499, 500] {
            for size in [6, 8, 10, 12, 25] {
                let pages = Pages::new(count, size, 0);
                let mut seen = Vec::new();
                for index in 0..pages.len() {
                    let start = pages.jump(&(index + 1).to_string()).unwrap();
                    let page = Pages::new(count, size, start);
                    seen.extend(page.range());
                    let buttons = page.numbers();
                    assert!(buttons.len() <= 7);
                    assert_eq!(buttons.first(), Some(&Some(0)));
                    assert_eq!(buttons.last(), Some(&Some(pages.len() - 1)));
                    assert!(buttons.contains(&Some(index)));
                    assert!(Pages::new(count, 9, start).range().contains(&start));
                }
                assert_eq!(seen, (0..count).collect::<Vec<_>>());
                assert_eq!(pages.jump(&(pages.len() + 1).to_string()), None);
                assert!(pages.jump("0").is_none());
                assert!(pages.jump("bad").is_none());
            }
        }
        assert_eq!(Pages::new(0, 10, 50).range(), 0..0);
        assert_eq!(Pages::new(12, 10, 50).range(), 10..12);
    }
}
