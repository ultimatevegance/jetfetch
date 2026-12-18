use super::*;
use gpui_kit::component::{Theme, ThemeMode};
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub base: Rgba,
    pub main: Rgba,
    pub card: Rgba,
    pub dialog: Rgba,
    pub line: Rgba,
    pub edge: Rgba,
    pub ink: Rgba,
    pub dim: Rgba,
    pub muted: Rgba,
    pub subtle: Rgba,
    pub hover: Rgba,
    pub blue: Rgba,
    pub tint: Rgba,
    pub green: Rgba,
    pub red: Rgba,
    pub orange: Rgba,
}

impl Palette {
    pub fn new(settings: &Settings) -> Self {
        let dark = settings.dark;
        let shade = |light, night| if dark { rgb(night) } else { rgb(light) };
        let blue = shade(0x0068e8, 0x69b5ff);
        let glass = settings.glass as f32 / 100.;
        let paper = shade(0xffffff, 0x282c36);
        Self {
            dark,
            base: shade(0xebf1fa, 0x111620).alpha(1. - glass),
            main: shade(0xf8faff, 0x171a23).alpha(0.42),
            card: paper.alpha(if glass == 0. { 1. } else { 0.73 }),
            dialog: shade(0xffffff, 0x242730),
            line: shade(0x304672, 0xdce6ff).alpha(0.10),
            edge: if dark {
                rgba(0xffffff13)
            } else {
                rgba(0xffffffc0)
            },
            ink: shade(0x171e31, 0xf5f7ff),
            dim: shade(0x414d63, 0xc6cfdf),
            muted: shade(0x606d84, 0xa8b5cb),
            subtle: shade(0x354d70, 0xe8efff).alpha(0.065),
            hover: shade(0x345081, 0xe8efff).alpha(0.095),
            blue,
            tint: blue.alpha(if dark { 0.18 } else { 0.115 }),
            green: shade(0x008854, 0x4ee7a5),
            red: shade(0xda275b, 0xff719d),
            orange: shade(0xb56a0a, 0xffbf62),
        }
    }

    pub fn category(self, kind: Category) -> (Icon, Rgba) {
        use Category::*;
        let (icon, color) = match kind {
            Movie => (Icon::Film, 0x9461eb),
            Music => (Icon::Music, 0xe84f92),
            Image => (Icon::Image, 0x16ac86),
            Document => (Icon::FileText, 0x3786f5),
            Archive => (Icon::FileArchive, 0xf19a27),
            Software => (Icon::Package, 0x6375ed),
            Other => (Icon::File, 0x8192ac),
        };
        let mut color = rgb(color);
        if self.dark {
            color.r += (1. - color.r) * 0.25;
            color.g += (1. - color.g) * 0.25;
            color.b += (1. - color.b) * 0.25;
        }
        (icon, color)
    }

    pub fn status(self, status: Status) -> Rgba {
        match status {
            Status::Active => self.blue,
            Status::Paused => self.orange,
            Status::Failed => self.red,
            Status::Complete => self.green,
            Status::Queued => self.muted,
        }
    }
}

pub fn backdrop(settings: &Settings) -> WindowBackgroundAppearance {
    if settings.glass > 0 {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    }
}

pub fn apply(settings: &Settings, cx: &mut App) {
    let p = Palette::new(settings);
    Theme::change(
        if p.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    Theme::update(cx, |theme| {
        // Kit's Root plugin paints this token *under* our view. An opaque
        // value here hides NSVisualEffectView, even with Blurred enabled.
        theme.tokens.background = transparent_black().into();
        theme.colors.foreground = p.ink.into();
        theme.colors.muted_foreground = p.muted.into();
        theme.colors.primary = p.blue.into();
        theme.radius = px(10.);
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Art {
    Mark,
    Inbox,
    Search,
    Media,
    History,
}

impl Art {
    fn svg(self) -> &'static [u8] {
        match self {
            Self::Mark => include_bytes!("../../assets/mark.svg"),
            Self::Inbox => include_bytes!("../../assets/inbox.svg"),
            Self::Search => include_bytes!("../../assets/search.svg"),
            Self::Media => include_bytes!("../../assets/media.svg"),
            Self::History => include_bytes!("../../assets/history.svg"),
        }
    }
}

type Rendered = Result<Arc<RenderImage>, ImageCacheError>;
#[derive(Default)]
struct ArtCache(HashMap<(Art, DevicePixels), Rendered>);

impl Global for ArtCache {}

pub fn logo(points: f32) -> impl IntoElement {
    artwork(Art::Mark, points)
}

pub fn artwork(art: Art, width: f32) -> impl IntoElement {
    let height = if art == Art::Mark {
        width
    } else {
        width * 0.65
    };
    // Rasterize at display resolution so the GPU never has to sample a large
    // texture down to a tiny mark. All illustrations share a 320×208 canvas.
    img(move |window: &mut Window, cx: &mut App| {
        let pixels = |points: f32| DevicePixels((points * window.scale_factor()).round() as i32);
        let bounds = size(pixels(width), pixels(height));
        let renderer = cx.svg_renderer();
        let cache = cx.default_global::<ArtCache>();
        let image = cache.0.entry((art, bounds.width)).or_insert_with(|| {
            let svg = renderer.parse_svg(art.svg())?;
            Ok(renderer.render_parsed(&svg, SvgSize::ExactSize(bounds))?)
        });
        Some(image.clone())
    })
    .w(px(width))
    .h(px(height))
    .flex_shrink_0()
}

pub fn icon(name: Icon, size: f32, color: Rgba) -> Svg {
    svg()
        .path(name.path())
        .size(px(size))
        .flex_shrink_0()
        .text_color(color)
}

pub fn row() -> Div {
    div().flex().items_center()
}
pub fn col() -> Div {
    div().flex().flex_col()
}
pub fn center() -> Div {
    row().justify_center()
}
pub fn spacer() -> Div {
    div().flex_1()
}
pub fn text(value: impl Into<SharedString>, size: f32, color: Rgba) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.45).round()))
        .text_color(color)
        .child(value.into())
}

pub fn clickable(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    center()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .flex_shrink_0()
        .active(|s| s.opacity(0.69))
        .focus_visible(|s| s.border_1().border_color(rgb(0x4399ff)))
}

pub fn pill(
    id: impl Into<ElementId>,
    label: &'static str,
    p: Palette,
    primary: bool,
) -> Stateful<Div> {
    let (background, foreground, hover) = if primary {
        (rgb(0x006fee), rgb(0xffffff), rgb(0x005fd2))
    } else {
        (p.subtle, p.dim, p.hover)
    };
    styled_pill(id, label, background, foreground, hover)
}

pub fn danger_pill(id: impl Into<ElementId>, label: &'static str) -> Stateful<Div> {
    styled_pill(id, label, rgb(0xd62250), rgb(0xffffff), rgb(0xbc173f))
}

fn styled_pill(
    id: impl Into<ElementId>,
    label: &'static str,
    background: Rgba,
    foreground: Rgba,
    hover: Rgba,
) -> Stateful<Div> {
    clickable(id, label)
        .h(px(38.))
        .px(px(17.))
        .gap(px(7.))
        .rounded_full()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(14.))
        .bg(background)
        .text_color(foreground)
        .hover(move |s| s.bg(hover))
}

pub fn tool(
    id: impl Into<ElementId>,
    label: &'static str,
    glyph: Icon,
    p: Palette,
) -> Stateful<Div> {
    clickable(id, label)
        .size(px(32.))
        .rounded_full()
        .hover(move |s| s.bg(p.hover))
        .child(icon(glyph, 18., p.dim))
}

pub fn drag_bar() -> Div {
    div().on_mouse_down(MouseButton::Left, |e, window, _| {
        if e.click_count == 2 {
            window.zoom_window();
        } else {
            window.start_window_move();
        }
    })
}

pub fn bytes(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB", "PiB"] {
        if value < 1024. {
            return if value == value.trunc() || value >= 100. {
                format!("{value:.0} {unit}")
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1024.;
    }
    format!("{value:.1} EiB")
}

pub fn rate(n: u64) -> String {
    format!("{}/s", bytes(n))
}

pub fn card(p: Palette) -> Div {
    col()
        .rounded(px(19.))
        .border_1()
        .border_color(p.edge)
        .bg(p.card)
        .overflow_hidden()
}

pub fn dot(color: Rgba, diameter: f32) -> Div {
    div()
        .flex_shrink_0()
        .size(px(diameter))
        .rounded_full()
        .bg(color)
}

pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    p: Palette,
) -> Stateful<Div> {
    let label = label.into();
    clickable(id, label.clone())
        .rounded(px(9.))
        .h(px(27.))
        .px(px(11.))
        .when(on, |s| {
            s.bg(if p.dark { rgb(0x434b5f) } else { rgb(0xffffff) })
                .shadow_sm()
        })
        .when(!on, |s| s.hover(move |s| s.bg(p.hover)))
        .child(text(label, 12., if on { p.ink } else { p.muted }).font_weight(FontWeight::MEDIUM))
}

pub fn segments(p: Palette) -> Div {
    row()
        .flex_shrink_0()
        .p(px(3.))
        .rounded(px(12.))
        .bg(p.subtle)
}
