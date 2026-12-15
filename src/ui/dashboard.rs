//! Charts use GPUI paths and native hit testing; no web view or chart service.
use super::*;
use std::f32::consts::{FRAC_PI_2, TAU};

fn title(label: &'static str, p: Palette) -> Div {
    text(label, 16., p.ink).font_weight(FontWeight::SEMIBOLD)
}

fn metric(
    label: &'static str,
    value: String,
    glyph: Icon,
    color: Rgba,
    p: Palette,
    compact: bool,
) -> Div {
    let (number, unit) = value.split_once(' ').unwrap_or((&value, ""));
    card(p)
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .justify_center()
        .gap(px(6.))
        .px(px(if compact { 15. } else { 21. }))
        .bg(linear_gradient(
            235.,
            linear_color_stop(color.alpha(if p.dark { 0.16 } else { 0.10 }), 0.),
            linear_color_stop(p.card, 0.88),
        ))
        .child(
            row()
                .gap(px(8.))
                .child(icon(glyph, 16., color))
                .child(text(label, 13., p.dim).font_weight(FontWeight::MEDIUM)),
        )
        .child(
            row()
                .gap(px(7.))
                .items_baseline()
                .child(text(number.to_string(), 28., p.ink).font_weight(FontWeight::BOLD))
                .child(text(unit.to_string(), 13., p.muted).font_weight(FontWeight::MEDIUM)),
        )
}

impl Downloader {
    pub(super) fn dashboard(&self, p: Palette, compact: bool, cx: &Context<Self>) -> Stateful<Div> {
        let history = self.library.history(self.days);
        let total: u64 = history.iter().map(|(_, d)| d.total()).sum();
        let today = history.last().map_or(0, |(_, d)| d.total());
        let count = self
            .library
            .tasks
            .iter()
            .filter(|item| item.status == Status::Active)
            .count();
        let gap = px(if compact { 12. } else { 16. });
        let mut categories = [0_u64; 7];
        for (_, day) in &history {
            for (dst, bytes) in categories.iter_mut().zip(day.bytes) {
                *dst += bytes;
            }
        }
        let history: Vec<_> = history
            .into_iter()
            .map(|(label, day)| (label, day.total()))
            .collect();
        let violet = if p.dark { rgb(0xb398ff) } else { rgb(0x8455e9) };
        col()
            .id("insights")
            .size_full()
            .overflow_y_scroll()
            .gap(gap)
            .child(
                row()
                    .w_full()
                    .h(px(98.))
                    .flex_shrink_0()
                    .gap(gap)
                    .child(metric(
                        t("speed"),
                        rate(self.speed()),
                        Icon::Gauge,
                        p.blue,
                        p,
                        compact,
                    ))
                    .child(metric(
                        t("today"),
                        bytes(today),
                        Icon::ArrowDownToLine,
                        violet,
                        p,
                        compact,
                    ))
                    .child(metric(
                        t("transfers"),
                        format!("{count} / {}", self.library.settings.parallel),
                        Icon::Activity,
                        p.green,
                        p,
                        compact,
                    )),
            )
            .child(self.speed_chart(p, cx))
            .child(
                row()
                    .w_full()
                    .flex_1()
                    .min_h(px(221.))
                    .gap(gap)
                    .child(self.volume_chart(history, total, p, cx))
                    .child(self.breakdown(categories, total, p, compact)),
            )
    }

    fn speed_chart(&self, p: Palette, cx: &Context<Self>) -> Div {
        let samples = self.speeds[(300 - self.seconds)..].to_vec();
        let peak = samples.iter().copied().max().unwrap_or(0);
        let avg = samples.iter().sum::<u64>() / self.samples.clamp(1, self.seconds) as u64;
        let max = if peak == 0 {
            1024 * 1024
        } else {
            (peak as f64 * 1.15).ceil() as u64
        };
        let highlight = self.highlight.filter(|i| *i < samples.len());
        let mut switches = segments(p);
        for seconds in [60, 300] {
            switches = switches.child(
                segment(
                    ("seconds", seconds),
                    format!("{} {}", seconds / 60, t("min")),
                    self.seconds == seconds,
                    p,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.seconds = seconds;
                    app.highlight = None;
                    cx.notify();
                })),
            );
        }
        let header = row()
            .gap(px(10.))
            .child(title(t("activity"), p))
            .child(
                row()
                    .gap(px(5.))
                    .px(px(8.))
                    .py(px(3.))
                    .rounded_full()
                    .bg(p.green.alpha(0.115))
                    .child(dot(p.green, 6.))
                    .child(text(t("live"), 11., p.green).font_weight(FontWeight::MEDIUM)),
            )
            .child(spacer())
            .child(text(t("peak"), 12., p.muted))
            .child(text(rate(peak), 12., p.dim).font_weight(FontWeight::MEDIUM))
            .child(div().h(px(12.)).w(px(1.)).bg(p.line))
            .child(text(t("avg"), 12., p.muted))
            .child(text(rate(avg), 12., p.dim).font_weight(FontWeight::MEDIUM))
            .child(switches.ml(px(6.)));
        let mut y_axis = col().w(px(81.)).h_full().justify_between().flex_shrink_0();
        let mut grid = col().absolute().inset_0().justify_between();
        let mut labels = row().ml(px(81.)).mt(px(4.)).justify_between();
        for i in 0..=4 {
            y_axis = y_axis.child(text(rate(max * (4 - i) / 4), 11., p.muted));
            grid = grid.child(div().w_full().h(px(1.)).bg(p.line));
            let prior = self.seconds * (4 - i as usize) / 4;
            labels = labels.child(text(
                if prior == 0 {
                    t("now").to_string()
                } else {
                    format!("-{prior}{}", t("sec"))
                },
                11.,
                p.muted,
            ));
        }
        let bounds = self.graph_bounds.clone();
        let mut graph = div()
            .id("speed-graph")
            .relative()
            .flex_1()
            .h_full()
            .child(grid)
            .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
                let b = app.graph_bounds.get();
                let x = ((event.position.x - b.origin.x) / b.size.width).clamp(0., 1.);
                let index = (x * (app.seconds - 1) as f32).round() as usize;
                if app.highlight != Some(index) {
                    app.highlight = Some(index);
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|app, over, _, cx| {
                if !over {
                    app.highlight = None;
                    cx.notify();
                }
            }));
        if peak == 0 {
            graph = graph.child(
                center().absolute().inset_0().child(
                    text(t("empty_chart"), 12., p.muted)
                        .bg(p.dialog)
                        .px_3()
                        .py_1()
                        .rounded_full(),
                ),
            );
        }
        if let Some(index) = highlight {
            let x = index as f32 / (self.seconds - 1) as f32;
            graph = graph
                .child(
                    div()
                        .absolute()
                        .left(relative(x))
                        .h_full()
                        .w(px(1.))
                        .bg(p.blue.alpha(0.55)),
                )
                .child(
                    text(rate(samples[index]), 12., rgb(0xffffff))
                        .absolute()
                        .top(px(6.))
                        .left(relative(x * 0.79))
                        .bg(rgb(0x146de5))
                        .rounded_md()
                        .px_2()
                        .py_1(),
                );
        }
        let curve = canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                bounds.set(b);
                let step = b.size.width / (samples.len() - 1) as f32;
                let y = |value| b.bottom() - b.size.height * (value as f32 / max as f32);
                let mut fill = PathBuilder::fill();
                let mut stroke = PathBuilder::stroke(px(2.35));
                for path in [&mut stroke, &mut fill] {
                    path.move_to(point(b.left(), y(samples[0])));
                    for i in 1..samples.len() {
                        let x = b.left() + step * i as f32;
                        let mid = x - step * 0.5;
                        path.cubic_bezier_to(
                            point(x, y(samples[i])),
                            point(mid, y(samples[i - 1])),
                            point(mid, y(samples[i])),
                        );
                    }
                }
                fill.line_to(b.bottom_right());
                fill.line_to(b.bottom_left());
                fill.close();
                if peak > 0
                    && let Ok(path) = fill.build()
                {
                    window.paint_path(
                        path,
                        linear_gradient(
                            180.,
                            linear_color_stop(p.blue.alpha(0.44), 0.),
                            linear_color_stop(p.blue.alpha(0.015), 1.),
                        ),
                    );
                }
                if let Ok(path) = stroke.build() {
                    window.paint_path(
                        path,
                        linear_gradient(
                            90.,
                            linear_color_stop(rgb(0x8a78ff), 0.),
                            linear_color_stop(rgb(0x18b9fa), 1.),
                        ),
                    );
                }
                let index = highlight.unwrap_or(samples.len() - 1);
                let pt = point(b.left() + step * index as f32, y(samples[index]));
                for (r, color) in [(7., p.blue.alpha(0.22)), (3.5, p.blue)] {
                    window.paint_quad(fill_quad(pt, r, color));
                }
            },
        )
        .size_full();
        card(p)
            .px(px(21.))
            .py(px(17.))
            .h(relative(0.415))
            .min_h(px(220.))
            .flex_shrink_0()
            .child(header)
            .child(
                row().mt(px(14.)).flex_1().child(y_axis).child(
                    div()
                        .h_full()
                        .flex_1()
                        .py(px(8.))
                        .pr(px(5.))
                        .flex()
                        .child(graph.child(curve)),
                ),
            )
            .child(labels)
    }

    fn volume_chart(
        &self,
        history: Vec<(String, u64)>,
        total: u64,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let mut switches = segments(p);
        for days in [7, 30] {
            switches = switches.child(
                segment(
                    ("days", days),
                    format!("{}{}", days, t("day")),
                    self.days == days,
                    p,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.days = days;
                    cx.notify();
                })),
            );
        }
        let high = history
            .iter()
            .map(|(_, n)| *n)
            .max()
            .unwrap_or_default()
            .max(1) as f32;
        let mut columns = row()
            .flex_1()
            .gap(px(if self.days == 7 { 8. } else { 3. }))
            .mt(px(12.));
        let mut labels = row().justify_between().mt(px(7.));
        for (index, (day, n)) in history.into_iter().enumerate() {
            let color = if p.dark { rgb(0x9e89ff) } else { rgb(0x8068f2) };
            let bar = col()
                .id(("volume", index))
                .flex_1()
                .h_full()
                .items_center()
                .justify_end()
                .child(
                    col()
                        .relative()
                        .justify_end()
                        .rounded(px(6.))
                        .w_full()
                        .max_w(px(27.))
                        .h_full()
                        .bg(p.subtle)
                        .child(
                            div()
                                .w_full()
                                .h(relative(n as f32 / high))
                                .min_h(px(if n > 0 { 4. } else { 0. }))
                                .rounded(px(6.))
                                .bg(linear_gradient(
                                    180.,
                                    linear_color_stop(color, 0.),
                                    linear_color_stop(rgb(0x4585ff), 1.),
                                )),
                        ),
                )
                .tooltip({
                    let detail = format!("{day}  ·  {}", bytes(n));
                    move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(w, cx)
                    }
                });
            columns = columns.child(bar);
            if self.days == 7 || index % 6 == 0 || index == 29 {
                labels = labels.child(text(day, 11., p.muted));
            }
        }
        card(p)
            .flex_1()
            .h_full()
            .px(px(18.))
            .py(px(16.))
            .child(
                row()
                    .child(title(t("volume"), p))
                    .child(spacer())
                    .child(switches),
            )
            .child(text(bytes(total), 20., p.ink).font_weight(FontWeight::SEMIBOLD))
            .child(columns)
            .child(labels)
    }

    fn breakdown(&self, amounts: [u64; 7], total: u64, p: Palette, compact: bool) -> Div {
        let diameter = if compact { 112. } else { 142. };
        let mut arcs = Vec::new();
        let mut legend = col().flex_1().min_w_0().gap(px(6.));
        let mut ranked = Category::ALL;
        ranked.sort_by_key(|c| std::cmp::Reverse(amounts[*c as usize]));
        for kind in ranked {
            let amount = amounts[kind as usize];
            let ratio = amount as f32 / total.max(1) as f32;
            let (_, color) = p.category(kind);
            if amount > 0 {
                arcs.push((ratio, color));
            }
            if amount > 0 || (total == 0 && kind as usize <= 3) {
                legend = legend.child(
                    row()
                        .gap(px(7.))
                        .child(dot(color, 8.))
                        .child(text(kind.label(), 12., p.dim).truncate())
                        .child(spacer())
                        .child(text(format!("{:.0}%", ratio * 100.), 12., p.muted)),
                );
            }
        }
        let ring = canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let mut start = -FRAC_PI_2;
                if arcs.is_empty() {
                    arcs.push((1., p.hover));
                }
                for (ratio, color) in arcs {
                    let span = ratio * TAU;
                    let pad = if ratio >= 0.99999 {
                        0.
                    } else {
                        0.021_f32.min(span * 0.12)
                    };
                    let mut path = PathBuilder::stroke(px(diameter * 0.107));
                    let radius = b.size.width * 0.425;
                    let steps = (span * 44.).ceil().max(2.) as usize;
                    for n in 0..=steps {
                        let a = start + pad + (span - 2. * pad) * n as f32 / steps as f32;
                        let pt = b.center() + point(radius * a.cos(), radius * a.sin());
                        if n == 0 {
                            path.move_to(pt);
                        } else {
                            path.line_to(pt);
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                    start += span;
                }
            },
        )
        .size_full();
        card(p)
            .w(relative(0.452))
            .h_full()
            .px(px(17.))
            .py(px(16.))
            .child(
                row()
                    .h(px(32.))
                    .child(title(t("distribution"), p))
                    .child(spacer())
                    .child(text(format!("{}{}", self.days, t("day")), 12., p.muted)),
            )
            .child(
                row()
                    .flex_1()
                    .gap(px(if compact { 10. } else { 20. }))
                    .child(
                        center()
                            .relative()
                            .size(px(diameter))
                            .flex_shrink_0()
                            .child(ring)
                            .child(
                                center().absolute().inset_0().child(
                                    text(bytes(total), if compact { 13. } else { 15. }, p.ink)
                                        .font_weight(FontWeight::SEMIBOLD),
                                ),
                            ),
                    )
                    .child(legend),
            )
    }
}

fn fill_quad(pt: Point<Pixels>, radius: f32, color: Rgba) -> PaintQuad {
    let r = px(radius);
    fill(Bounds::new(pt - point(r, r), size(r * 2., r * 2.)), color).corner_radii(r)
}
