#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod bridge;
mod engine;
mod feeds;
mod history;
mod i18n;
mod model;
mod publication;
mod runtime;
#[cfg(test)]
mod tests;
mod torrent;
mod ui;
mod video;
mod worker;

use gpui::{prelude::*, *};
use model::Store;
use std::borrow::Cow;
use worker::{Command, Worker};

struct Assets;
impl AssetSource for Assets {
    fn load(&self, name: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match name {
            "mark.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/mark.svg")))),
            "inbox.svg" => Ok(Some(Cow::Borrowed(include_bytes!("../assets/inbox.svg")))),
            _ => gpui_kit::assets::AllAssets.load(name),
        }
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::AllAssets.list(path)
    }
}

fn main() -> anyhow::Result<()> {
    let root = Store::location()?;
    if !bridge::startup(&root)? {
        return Ok(());
    }
    let profile = Store::open(&root);
    let app = gpui_kit::application().with_assets(Assets);
    #[cfg(target_os = "macos")]
    app.on_open_urls(bridge::opened);
    app.run(move |cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let (store, library) = match profile {
            Ok(library) => library,
            Err(error) => return ui::startup::problem(root, error, cx),
        };
        library.settings.language.activate();
        ui::bind_keys(cx);
        ui::theme::apply(&library.settings, cx);
        let (sender, events, worker) = Worker::spawn(store, library.clone());
        let mut worker = Some(worker);
        let stop = sender.clone();
        cx.on_app_quit(move |_| {
            let _ = stop.send(Command::Quit);
            if let Some(worker) = worker.take() {
                let _ = worker.join();
            }
            async {}
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1120.), px(742.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(860.), px(590.))),
            window_background: ui::theme::backdrop(&library.settings),
            titlebar: Some(TitlebarOptions {
                title: Some("JetFetch".into()),
                appears_transparent: cfg!(target_os = "macos"),
                traffic_light_position: Some(point(px(20.), px(19.))),
            }),
            app_id: Some("app.jetfetch.JetFetch".into()),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| ui::Downloader::new(library, sender, events, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}
