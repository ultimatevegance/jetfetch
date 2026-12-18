//! Native status items are owned by the main window. Callbacks only enqueue
//! commands: neither AppKit nor a Win32 menu callback may re-enter GPUI.
use super::*;
use crate::i18n::Language;
use std::sync::Arc;
use tray_icon::{
    TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Show,
    New,
    Search,
    Pause,
    Resume,
    Settings,
    About,
    Quit,
}

const ACTIONS: [(Action, &str); 8] = [
    (Action::Show, "show_jetfetch"),
    (Action::New, "new_menu"),
    (Action::Search, "torrent_search"),
    (Action::Pause, "pause_all"),
    (Action::Resume, "resume_all"),
    (Action::Settings, "preferences"),
    (Action::About, "about_title"),
    (Action::Quit, "quit"),
];

#[derive(Debug, PartialEq, Eq)]
struct Summary {
    language: Language,
    active: usize,
    queued: usize,
    paused: usize,
    seeding: usize,
    download: u64,
    upload: u64,
    offline: bool,
}

impl Summary {
    fn new(library: &Library, index: &transfers::TransferIndex, offline: bool) -> Self {
        // Progress events are frequent; history can contain tens of thousands
        // of entries. Only the active and seeding rows can update the rates.
        let tasks = &library.tasks;
        Self {
            language: library.settings.language,
            active: index.active.len(),
            queued: index.counts[Status::Queued as usize],
            paused: index.counts[Status::Paused as usize],
            seeding: index.seeding.len(),
            download: index.active.iter().map(|&i| tasks[i].speed).sum(),
            upload: index
                .active
                .iter()
                .chain(&index.seeding)
                .map(|&i| tasks[i].upload)
                .sum(),
            offline,
        }
    }

    fn enabled(&self, action: Action) -> bool {
        match action {
            Action::Pause => self.active > 0 || self.queued > 0,
            Action::Resume => self.paused > 0,
            _ => true,
        }
    }

    fn counts(&self) -> String {
        format!(
            "{} {}  ·  {} {}  ·  {} {}",
            t("active"),
            self.active,
            t("queued"),
            self.queued,
            t("seeding"),
            self.seeding
        )
    }
}

pub(super) struct StatusMenu {
    icon: TrayIcon,
    counts: MenuItem,
    speeds: MenuItem,
    actions: Vec<MenuItem>,
    last: Option<Summary>,
}

fn artwork(cx: &App) -> anyhow::Result<tray_icon::Icon> {
    #[cfg(target_os = "macos")]
    let svg = include_bytes!("../../assets/status.svg");
    #[cfg(windows)]
    let svg = include_bytes!("../../assets/mark.svg");
    let renderer = cx.svg_renderer();
    let svg = renderer.parse_svg(svg)?;
    let edge = if cfg!(windows) { 32 } else { 36 };
    let size = size(DevicePixels(edge), DevicePixels(edge));
    let image = renderer.render_parsed(&svg, SvgSize::ExactSize(size))?;
    let mut rgba = image.as_bytes(0).unwrap_or_default().to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2); // GPUI stores BGRA.
    }
    Ok(tray_icon::Icon::from_rgba(rgba, edge as u32, edge as u32)?)
}

impl StatusMenu {
    pub(super) fn install(
        library: &Library,
        index: &transfers::TransferIndex,
        window: &mut Window,
        cx: &mut Context<Downloader>,
    ) -> anyhow::Result<Self> {
        let speeds = MenuItem::new("JetFetch", false, None);
        let counts = MenuItem::new("JetFetch", false, None);
        let menu = Menu::with_items(&[&speeds, &counts])?;
        let mut actions = Vec::new();
        for (action, key) in ACTIONS {
            if matches!(
                action,
                Action::Show | Action::Pause | Action::Settings | Action::Quit
            ) {
                menu.append(&PredefinedMenuItem::separator())?;
            }
            let item = MenuItem::with_id(key, t(key), true, None);
            menu.append(&item)?;
            actions.push(item);
        }
        let builder = TrayIconBuilder::new()
            .with_tooltip("JetFetch")
            .with_menu(Box::new(menu));
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(artwork(cx)?);
        #[cfg(windows)]
        let builder = builder
            .with_icon(artwork(cx)?)
            .with_menu_on_left_click(false);
        let icon = builder.build()?;
        let (tx, rx) = async_channel::unbounded();
        #[cfg(windows)]
        let clicks = tx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            if let Some((action, _)) = ACTIONS.iter().find(|(_, key)| event.id.as_ref() == *key) {
                let _ = tx.try_send(*action);
            }
        })));
        // Install a handler on both platforms so that unused mouse movement
        // events never accumulate in tray-icon's default unbounded receiver.
        TrayIconEvent::set_event_handler(Some(move |_event| {
            #[cfg(windows)]
            if matches!(
                _event,
                TrayIconEvent::Click {
                    button: tray_icon::MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                }
            ) {
                let _ = clicks.try_send(Action::Show);
            }
        }));
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(action) = rx.recv().await {
                if view
                    .update_in(cx, |app, w, cx| app.tray_action(action, w, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        // Intercept close only if a tray icon was actually installed.
        window.on_window_should_close(cx, |window, cx| !hide(window, cx));
        let mut status = Self {
            icon,
            speeds,
            counts,
            actions,
            last: None,
        };
        status.update(library, index, false);
        Ok(status)
    }

    pub(super) fn update(
        &mut self,
        library: &Library,
        index: &transfers::TransferIndex,
        offline: bool,
    ) {
        let state = Summary::new(library, index, offline);
        let old = self.last.as_ref();
        if old == Some(&state) {
            return;
        }
        let translate = old.is_some_and(|s| s.language != state.language);
        for ((action, key), item) in ACTIONS.iter().zip(&self.actions) {
            if translate {
                item.set_text(t(key));
            }
            if old.is_none_or(|s| s.enabled(*action) != state.enabled(*action)) {
                item.set_enabled(state.enabled(*action));
            }
        }
        let speeds = if state.offline {
            t("disconnected").to_owned()
        } else {
            format!("↓ {}     ↑ {}", rate(state.download), rate(state.upload))
        };
        let counts = state.counts();
        if old.is_none_or(|s| {
            translate
                || (s.active, s.queued, s.seeding) != (state.active, state.queued, state.seeding)
        }) {
            self.counts.set_text(&counts);
        }
        self.speeds.set_text(&speeds);
        let _ = self
            .icon
            .set_tooltip(Some(format!("JetFetch\n{speeds}\n{counts}")));
        self.last = Some(state);
    }
}

impl Downloader {
    fn tray_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Quit => cx.quit(),
            Action::Pause => self.send(Command::Pause(None), cx),
            Action::Resume => self.send(Command::Resume(None), cx),
            action => {
                show_window(window, cx);
                // Never discard a draft or a download confirmation.
                if self.panel.is_some() || self.submitting {
                    return;
                }
                match action {
                    Action::New => self.show(Panel::New, window, cx),
                    Action::Search => self.select(Filter::Torrents, window, cx),
                    Action::Settings => self.show(Panel::Settings, window, cx),
                    Action::About => self.about(false, window, cx),
                    _ => (),
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn hide(_: &Window, cx: &App) -> bool {
    cx.hide();
    true
}

#[cfg(windows)]
fn hide(window: &Window, _: &App) -> bool {
    set_visible(window, false)
}

#[cfg(windows)]
pub(super) fn set_visible(window: &Window, visible: bool) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOW, ShowWindowAsync};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return false;
    };
    // SAFETY: The borrowed HWND belongs to this live GPUI window. Posting
    // instead of dispatching avoids synchronous WM_SHOWWINDOW re-entrancy.
    unsafe { ShowWindowAsync(win.hwnd.get() as _, if visible { SW_SHOW } else { SW_HIDE }) != 0 }
}

#[cfg(test)]
mod tests {
    use super::{Action, Download, Library, Status, Summary, Uuid, transfers};
    use serde_json::json;

    #[test]
    fn status_uses_only_live_jobs_and_enables_applicable_actions() {
        let mut library = Library::default();
        let current = |library: &Library| {
            Summary::new(
                library,
                &transfers::TransferIndex::new(&library.tasks),
                false,
            )
        };
        let idle = current(&library);
        assert!(!idle.enabled(Action::Pause) && !idle.enabled(Action::Resume));
        for status in [
            Status::Complete,
            Status::Failed,
            Status::Paused,
            Status::Queued,
            Status::Active,
            Status::Complete,
        ] {
            let mut task: Download = serde_json::from_value(json!({
                "id":Uuid::new_v4(), "name":"example", "url":"https://example.org/",
                "directory":".","status":status,"created":0,"total":1,"done":0
            }))
            .unwrap();
            task.speed = 512;
            task.upload = 20;
            library.tasks.push(task);
        }
        let last = library.tasks.last_mut().unwrap();
        last.peer = Some(
            serde_json::from_value(json!({"hash":"a".repeat(40),"ready":true,"selected":[]}))
                .unwrap(),
        );
        last.gid = Some("seed".into());
        let busy = current(&library);
        assert_eq!(
            (busy.active, busy.queued, busy.paused, busy.seeding),
            (1, 1, 1, 1)
        );
        assert_eq!((busy.download, busy.upload), (512, 40));
        assert!(busy.enabled(Action::Pause) && busy.enabled(Action::Resume));
    }
}
