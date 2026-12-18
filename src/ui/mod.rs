mod about;
mod covers;
mod dashboard;
mod dialogs;
mod discovery;
mod history;
pub(crate) mod icons;
mod media;
mod options;
mod start;
pub mod startup;
#[cfg(any(target_os = "macos", windows))]
mod status_menu;
mod subscriptions;
mod swarm;
pub mod theme;
mod transfers;

use crate::i18n::t;
use crate::{
    model::{Batch, Category, Download, Library, Settings, Status},
    worker::{BulkAction, Client, Command, Event},
};
use gpui::{prelude::*, *};
use gpui_kit::component::input::{self, Input, InputEvent, InputState, Textarea, TextareaState};
use icons::Icon;
use options::{Options, SettingsTab};
use start::Start;
use std::{collections::HashSet, path::PathBuf, time::Duration};
use theme::*;
use uuid::Uuid;

actions!(
    downloader,
    [
        Quit,
        Add,
        Preferences,
        Find,
        Confirm,
        ShowHistory,
        About,
        CheckUpdates,
        FindTorrents,
        CloseWindow
    ]
);

pub fn bind_keys(cx: &mut App) {
    let key = |mac, other| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    cx.bind_keys([
        KeyBinding::new(key("cmd-q", "ctrl-q"), Quit, None),
        KeyBinding::new(key("cmd-n", "ctrl-n"), Add, None),
        KeyBinding::new(key("cmd-,", "ctrl-,"), Preferences, None),
        KeyBinding::new(key("cmd-f", "ctrl-f"), Find, None),
        KeyBinding::new(key("cmd-shift-f", "ctrl-shift-f"), FindTorrents, None),
        KeyBinding::new(key("cmd-shift-h", "ctrl-h"), ShowHistory, None),
        KeyBinding::new(key("cmd-enter", "ctrl-enter"), Confirm, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    #[cfg(target_os = "macos")]
    cx.bind_keys([KeyBinding::new("cmd-w", CloseWindow, None)]);
    menus(cx);
}

pub(crate) fn show_window(window: &Window, cx: &App) {
    #[cfg(windows)]
    status_menu::set_visible(window, true);
    window.activate_window();
    cx.activate(true);
}

fn menus(cx: &mut App) {
    cx.set_menus([
        Menu::new("JetFetch").items([
            MenuItem::action(t("about_title"), About),
            MenuItem::action(t("check_updates"), CheckUpdates),
            MenuItem::Separator,
            MenuItem::action(t("preferences"), Preferences),
            MenuItem::Separator,
            MenuItem::action(t("quit"), Quit),
        ]),
        Menu::new(t("file")).items([
            MenuItem::action(t("new_menu"), Add),
            MenuItem::action(t("torrent_search"), FindTorrents),
            MenuItem::action(t("history_title"), ShowHistory),
        ]),
        Menu::new(t("edit")).items([
            MenuItem::action(t("undo"), input::Undo),
            MenuItem::action(t("redo"), input::Redo),
            MenuItem::Separator,
            MenuItem::action(t("cut"), input::Cut),
            MenuItem::action(t("copy"), input::Copy),
            MenuItem::action(t("paste"), input::Paste),
            MenuItem::action(t("select_all"), input::SelectAll),
            MenuItem::Separator,
            MenuItem::action(t("search"), Find),
        ]),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    Dashboard,
    Media,
    Torrents,
    Feeds,
    History,
    All,
    State(Status),
    Type(Category),
}

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Self::Dashboard => t("dashboard"),
            Self::Media => t("video_name"),
            Self::Torrents => t("torrent_search"),
            Self::Feeds => t("subscriptions"),
            Self::History => t("history"),
            Self::All => t("all"),
            Self::State(s) => s.label(),
            Self::Type(c) => c.label(),
        }
    }
    fn matches(self, task: &Download) -> bool {
        match self {
            Self::Dashboard | Self::Media | Self::Torrents | Self::Feeds | Self::All => true,
            Self::History => matches!(task.status, Status::Complete | Status::Failed),
            Self::State(s) => task.status == s,
            Self::Type(c) => Category::of(&task.name) == c,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    New,
    Settings,
    About,
    Details(Uuid),
    Remove(Uuid),
    RemoveSelected,
    Schedule,
    ScheduleMedia,
    ClearHistory,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Recent,
    Size,
    Name,
}

pub struct Downloader {
    focus: FocusHandle,
    modal_focus: FocusHandle,
    library: Library,
    index: transfers::TransferIndex,
    #[cfg(any(target_os = "macos", windows))]
    status_menu: Option<status_menu::StatusMenu>,
    history: history::History,
    sender: Client,
    offline: Option<String>,
    filter: Filter,
    inspected: Option<Uuid>,
    show_trackers: bool,
    sort: Sort,
    selecting: bool,
    selected: HashSet<Uuid>,
    // Freeze exactly what the confirmation dialog describes, even if the
    // underlying list is reordered or filtered while it's open.
    targets: HashSet<Uuid>,
    panel: Option<Panel>,
    draft: Settings,
    destination: PathBuf,
    search: Entity<InputState>,
    links: Entity<TextareaState>,
    media: media::Media,
    discovery: discovery::Discovery,
    feeds: subscriptions::Subscriptions,
    covers: covers::Covers,
    filename: Entity<InputState>,
    checksum: Entity<InputState>,
    options: Options,
    update: about::Check,
    start: Start,
    start_time: Entity<InputState>,
    mirrors: bool,
    torrent: Option<std::sync::Arc<crate::torrent::Torrent>>,
    torrent_request: Option<Uuid>,
    submitting: bool,
    error: Option<String>,
    toast: Option<String>,
    toast_timer: Option<Task<()>>,
    speeds: [u64; 300],
    samples: usize,
    seconds: usize,
    days: usize,
    highlight: Option<usize>,
    graph_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
}

impl Downloader {
    pub fn new(
        library: Library,
        sender: Client,
        events: async_channel::Receiver<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let links = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(4)
                .placeholder(t("links_hint"))
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("search")));
        cx.subscribe(&search, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                app.end_selection();
                app.inspect(None, cx);
                if app.filter != Filter::History {
                    app.filter = Filter::All;
                }
            }
            cx.notify();
        })
        .detach();
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(event) = events.recv().await {
                if view
                    .update_in(cx, |app, window, cx| app.receive(event, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |view, cx| {
            let mut inbox = crate::bridge::Inbox::default();
            loop {
                let wake;
                (inbox, wake) = cx
                    .background_executor()
                    .spawn(async move {
                        let wake = inbox.poll();
                        (inbox, wake)
                    })
                    .await;
                if view
                    .update_in(cx, |app, window, cx| {
                        use crate::bridge::Import;
                        if wake {
                            show_window(window, cx);
                        }
                        if app.panel.is_none()
                            && !app.submitting
                            && let Some(item) = inbox.take()
                        {
                            match item {
                                Import::Show => (),
                                Import::Direct { links } => {
                                    app.show(Panel::New, window, cx);
                                    app.links.update(cx, |s, cx| {
                                        s.set_value(links.join("\n"), window, cx)
                                    });
                                }
                                Import::Local { path } => {
                                    app.show(Panel::New, window, cx);
                                    app.load_torrent(path, window, cx);
                                }
                                Import::Video { url } => {
                                    app.media.set_playlist(false);
                                    app.select(Filter::Media, window, cx);
                                    app.media
                                        .input
                                        .update(cx, |s, cx| s.set_value(url, window, cx));
                                }
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        })
        .detach();
        cx.spawn(async |view, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if view
                    .update(cx, |app, cx| {
                        app.speeds.rotate_left(1);
                        app.speeds[299] = app.speed();
                        app.samples = (app.samples + 1).min(300);
                        if app.filter == Filter::Dashboard {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.subscribe(&links, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        let draft = library.settings.clone();
        let discovery = discovery::Discovery::new(&draft, window, cx);
        let media = media::Media::new(draft.directory.clone(), window, cx);
        let index = transfers::TransferIndex::new(&library.tasks);
        #[cfg(any(target_os = "macos", windows))]
        let status_menu = status_menu::StatusMenu::install(&library, &index, window, cx)
            .inspect_err(|err| eprintln!("JetFetch status menu: {err:#}"))
            .ok();
        Self {
            focus,
            modal_focus: cx.focus_handle(),
            index,
            #[cfg(any(target_os = "macos", windows))]
            status_menu,
            history: Default::default(),
            library,
            sender,
            offline: None,
            filter: Filter::Dashboard,
            inspected: None,
            show_trackers: false,
            sort: Sort::Recent,
            selecting: false,
            selected: HashSet::new(),
            targets: HashSet::new(),
            panel: None,
            destination: draft.directory.clone(),
            draft,
            search,
            links,
            media,
            discovery,
            feeds: subscriptions::Subscriptions::new(window, cx),
            covers: Default::default(),
            filename: cx.new(|cx| InputState::new(window, cx).placeholder(t("name_hint"))),
            checksum: cx.new(|cx| InputState::new(window, cx).placeholder(t("hash_hint"))),
            options: Options::new(window, cx),
            update: Default::default(),
            start: Start::Now,
            start_time: cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD HH:MM")),
            mirrors: false,
            torrent: None,
            torrent_request: None,
            submitting: false,
            error: None,
            toast: None,
            toast_timer: None,
            speeds: [0; 300],
            samples: 0,
            seconds: 60,
            days: 7,
            highlight: None,
            graph_bounds: Default::default(),
        }
    }

    fn receive(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Snapshot(next) => {
                if self.library.settings.language != next.settings.language {
                    next.settings.language.activate();
                    menus(cx);
                    for (field, key) in [
                        (&self.search, "search"),
                        (&self.media.input, "video_hint"),
                        (&self.discovery.input, "torrent_query"),
                        (&self.feeds.input, "feed_hint"),
                        (&self.feeds.search, "feed_search"),
                        (&self.filename, "name_hint"),
                        (&self.checksum, "hash_hint"),
                    ] {
                        field.update(cx, |s, cx| s.set_placeholder(t(key), window, cx));
                    }
                    self.links
                        .update(cx, |s, cx| s.set_placeholder(t("links_hint"), window, cx));
                }
                if self.library.settings.dark != next.settings.dark
                    || self.library.settings.glass != next.settings.glass
                {
                    self.appearance(&next.settings, window, cx);
                }
                if self.library.settings.directory != next.settings.directory
                    && self.media.directory == self.library.settings.directory
                {
                    self.media.directory = next.settings.directory.clone();
                }
                if self.library.settings.search_sources != next.settings.search_sources
                    || self.library.settings.proxy != next.settings.proxy
                    || self.library.settings.feeds != next.settings.feeds
                    || self.library.settings.language != next.settings.language
                {
                    self.discovery.reset(&self.library.settings, &next.settings);
                    if self.library.settings.proxy == next.settings.proxy
                        && self.library.settings.feeds != next.settings.feeds
                    {
                        self.feeds
                            .remember_added(&self.discovery, &self.library.settings.feeds);
                    }
                }
                if self.library.settings.proxy != next.settings.proxy {
                    self.reset_covers(cx);
                    self.feeds.invalidate();
                }
                self.index = transfers::TransferIndex::new(&next.tasks);
                if self.selecting {
                    let rows = self.index.visible(
                        &next.tasks,
                        self.filter,
                        self.sort,
                        self.search.read(cx).value().trim().to_lowercase(),
                    );
                    if rows.is_empty() {
                        self.end_selection();
                    } else if !self.selected.is_empty() {
                        self.selected = rows
                            .iter()
                            .map(|&i| next.tasks[i].id)
                            .filter(|id| self.selected.contains(id))
                            .collect();
                    }
                }
                self.library = *next;
                if self.filter == Filter::Feeds && self.feeds.unloaded() {
                    self.refresh_feed(cx);
                }
            }
            Event::Progress(updates) => {
                if self.library.apply_progress(updates) && self.sort == Sort::Size {
                    self.index.invalidate_sizes();
                }
            }
            Event::Engine(error) => self.offline = error,
            Event::Error(error) => {
                self.submitting = false;
                if self.panel.is_some() {
                    self.error = Some(error);
                } else {
                    self.message(error, cx);
                }
            }
            Event::Added(count) => {
                self.panel = None;
                self.torrent = None;
                self.submitting = false;
                self.select(Filter::All, window, cx);
                self.message(format!("{} · {count}", t("added")), cx);
            }
            Event::Cleared(n) => {
                self.submitting = false;
                self.panel = None;
                self.focus.focus(window, cx);
                self.message(format!("{} · {n}", t("history_cleared")), cx);
            }
            Event::Changed(count) => {
                let message = if self.panel == Some(Panel::RemoveSelected) {
                    t("removed_tasks")
                } else {
                    t("updated_tasks")
                };
                self.submitting = false;
                self.end_selection();
                self.close(window, cx);
                self.message(format!("{message} · {count}"), cx);
            }
            Event::Exported => self.message(t("history_exported"), cx),
            Event::Saved => {
                self.panel = None;
                self.submitting = false;
                self.focus.focus(window, cx);
                self.message(t("saved"), cx);
            }
        }
        #[cfg(any(target_os = "macos", windows))]
        if let Some(menu) = &mut self.status_menu {
            menu.update(&self.library, &self.index, self.offline.is_some());
        }
        cx.notify();
    }

    fn speed(&self) -> u64 {
        self.index
            .active
            .iter()
            .map(|&index| self.library.tasks[index].speed)
            .sum()
    }

    fn send(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.sender.send(command).is_err() {
            self.submitting = false;
            self.message(t("restart"), cx);
        }
    }

    fn message(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.toast = Some(message.into());
        self.toast_timer = Some(cx.spawn(async |view, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = view.update(cx, |app, cx| {
                app.toast = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn appearance(&self, settings: &Settings, window: &mut Window, cx: &mut Context<Self>) {
        window.set_background_appearance(backdrop(settings));
        apply(settings, cx);
    }

    fn end_selection(&mut self) {
        self.selecting = false;
        self.selected.clear();
    }

    fn select(&mut self, filter: Filter, window: &mut Window, cx: &mut Context<Self>) {
        self.end_selection();
        self.inspect(None, cx);
        self.filter = filter;
        self.highlight = None;
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        if filter == Filter::Feeds && self.feeds.unloaded() {
            self.refresh_feed(cx);
        }
        if filter == Filter::Media {
            self.check_tools(cx);
            self.media.input.update(cx, |s, cx| s.focus(window, cx));
        } else if filter == Filter::Torrents {
            self.discovery.input.update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn show(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        if let Panel::Details(id) = panel
            && self
                .library
                .tasks
                .iter()
                .any(|d| d.id == id && d.peer.is_some())
        {
            self.inspect(Some(id), cx);
            self.focus.focus(window, cx);
            return;
        }
        self.panel = Some(panel);
        self.torrent_request = None;
        self.error = None;
        self.toast = None;
        self.modal_focus.focus(window, cx);
        match panel {
            Panel::New => {
                self.destination = self.library.settings.directory.clone();
                self.start = Start::Now;
                self.set_time(None, window, cx);
                self.mirrors = false;
                self.torrent = None;
                self.links.update(cx, |s, cx| {
                    s.set_value("", window, cx);
                    s.focus(window, cx);
                });
                for input in [&self.filename, &self.checksum] {
                    input.update(cx, |s, cx| s.set_value("", window, cx));
                }
            }
            Panel::Settings => {
                self.draft = self.library.settings.clone();
                self.options.load(&self.draft, window, cx);
            }
            Panel::RemoveSelected => self.targets.clone_from(&self.selected),
            Panel::Schedule | Panel::ScheduleMedia => {
                self.start = Start::Scheduled;
                let mut at = None;
                if panel == Panel::Schedule {
                    self.targets = self
                        .library
                        .tasks
                        .iter()
                        .filter(|task| self.selected.contains(&task.id) && task.can_schedule())
                        .map(|task| task.id)
                        .collect();
                    if self.targets.len() == 1 {
                        at = self
                            .library
                            .tasks
                            .iter()
                            .find(|task| self.targets.contains(&task.id))
                            .and_then(|task| task.scheduled_at);
                    }
                }
                self.set_time(at, window, cx);
            }
            _ => (),
        }
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        if self.panel == Some(Panel::Settings) {
            self.appearance(&self.library.settings, window, cx);
        }
        self.panel = None;
        self.targets.clear();
        if !self.selecting {
            self.selected.clear();
        }
        self.torrent_request = None;
        self.error = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(value) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let lines: Vec<_> = value
                .lines()
                .map(str::trim)
                .filter(|s| {
                    let s = s.to_ascii_lowercase();
                    ["https://", "http://", "ftp://", "magnet:?"]
                        .iter()
                        .any(|prefix| s.starts_with(prefix))
                })
                .collect();
            if !lines.is_empty() {
                let old = self.links.read(cx).value();
                let joined = if old.trim().is_empty() {
                    lines.join("\n")
                } else {
                    format!("{}\n{}", old.trim(), lines.join("\n"))
                };
                self.links
                    .update(cx, |s, cx| s.set_value(joined, window, cx));
                self.error = None;
                cx.notify();
                return;
            }
        }
        self.error = Some(t("clipboard_empty").into());
        cx.notify();
    }

    // Submission and rendering must agree about which fields are applicable,
    // including when a pasted or redirected magnet replaces a direct link.
    fn torrent_input(&self, cx: &App) -> bool {
        self.torrent.is_some()
            || self.links.read(cx).value().lines().any(|s| {
                s.trim()
                    .get(..7)
                    .is_some_and(|s| s.eq_ignore_ascii_case("magnet:"))
            })
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || self.torrent_request.is_some() {
            return;
        }
        self.error = None;
        let scheduled_at = if matches!(
            self.panel,
            Some(Panel::New | Panel::Schedule | Panel::ScheduleMedia)
        ) && self.start == Start::Scheduled
        {
            match crate::schedule::parse(&self.start_time.read(cx).value()) {
                Ok(at) => Some(at),
                Err(error) => {
                    self.error = Some(error.to_string());
                    cx.notify();
                    return;
                }
            }
        } else {
            None
        };
        match self.panel {
            None if self.filter == Filter::Torrents => self.search_torrents(cx),
            None if self.filter == Filter::Media => {
                if self.media.preview.is_some() {
                    self.add_media(None, cx);
                } else {
                    self.analyze(cx);
                }
            }
            Some(Panel::New) => {
                self.submitting = true;
                let torrent = self.torrent_input(cx);
                self.send(
                    Command::Add(Batch {
                        links: self.links.read(cx).value().to_string(),
                        name: if torrent {
                            String::new()
                        } else {
                            self.filename.read(cx).value().to_string()
                        },
                        checksum: if torrent {
                            String::new()
                        } else {
                            self.checksum.read(cx).value().to_string()
                        },
                        directory: self.destination.clone(),
                        paused: self.start == Start::Paused,
                        scheduled_at,
                        mirrors: !torrent && self.mirrors,
                        torrent: self.torrent.clone(),
                        video: None,
                        clips: Vec::new(),
                        captions: None,
                    }),
                    cx,
                );
            }
            Some(Panel::About) => self.check_updates(cx),
            Some(Panel::Settings) => match self.options.read(&self.draft, cx) {
                Ok(settings) => {
                    self.submitting = true;
                    self.send(Command::Configure(settings), cx);
                }
                Err(error) => self.error = Some(error.to_string()),
            },
            Some(Panel::RemoveSelected | Panel::Schedule) => {
                let action = if self.panel == Some(Panel::RemoveSelected) {
                    BulkAction::Remove
                } else {
                    BulkAction::Schedule(scheduled_at)
                };
                self.submitting = true;
                self.send(Command::Bulk(action, self.targets.clone()), cx);
            }
            Some(Panel::ScheduleMedia) => self.add_media(scheduled_at, cx),
            Some(Panel::ClearHistory) => {
                self.submitting = true;
                let ids = self.history.clear.clone();
                self.send(Command::ClearCompleted(ids), cx);
            }
            Some(Panel::Remove(id)) => {
                self.inspect(None, cx);
                self.send(Command::Remove(id), cx);
                self.close(window, cx);
            }
            _ => (),
        }
        cx.notify();
    }

    fn inspect(&mut self, id: Option<Uuid>, cx: &mut Context<Self>) {
        if self.inspected != id {
            self.inspected = id;
            self.show_trackers = false;
            self.send(Command::Inspect(id), cx);
            cx.notify();
        }
    }

    fn load_torrent(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.review_torrent(
            move || crate::torrent::Torrent::read(&path).map(crate::feeds::Review::File),
            window,
            cx,
        )
    }

    fn review_torrent(
        &mut self,
        read: impl FnOnce() -> anyhow::Result<crate::feeds::Review> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel != Some(Panel::New) || self.submitting {
            return;
        }
        let request = Uuid::new_v4();
        let source = self.links.read(cx).value();
        self.torrent_request = Some(request);
        self.error = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move { read() });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, move |app, w, cx| {
                if app.panel != Some(Panel::New) || app.torrent_request != Some(request) {
                    return;
                }
                app.torrent_request = None;
                cx.notify();
                if app.links.read(cx).value() != source {
                    return;
                }
                match result {
                    Ok(review) => {
                        match review {
                            crate::feeds::Review::File(meta) => app.torrent = Some(meta.into()),
                            crate::feeds::Review::Magnet(link) => {
                                app.torrent = None;
                                for input in [&app.filename, &app.checksum] {
                                    input.update(cx, |s, cx| s.set_value("", w, cx));
                                }
                                app.links.update(cx, |s, cx| s.set_value(link, w, cx));
                            }
                        }
                        app.error = None;
                        app.mirrors = false;
                        app.modal_focus.focus(w, cx);
                    }
                    Err(error) => app.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn connect_chrome(&mut self, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async { crate::bridge::register_chrome() });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, move |app, cx| {
                app.message(
                    if result.is_ok() {
                        t("chrome_ready")
                    } else {
                        t("chrome_failed")
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    fn choose_torrent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reply = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("bt_open").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = reply.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = view.update_in(cx, |app, w, cx| app.load_torrent(path, w, cx));
            }
        })
        .detach();
    }

    fn choose_directory(&mut self, cx: &mut Context<Self>) {
        let panel = self.panel;
        let reply = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("choose_folder").into()),
        });
        cx.spawn(async move |view, cx| {
            let result = reply.await;
            let _ = view.update(cx, move |app, cx| {
                if app.panel != panel {
                    return;
                }
                match result {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        if panel == Some(Panel::New) {
                            app.destination = paths[0].clone();
                        } else if panel.is_none() && app.filter == Filter::Media {
                            app.media.directory = paths[0].clone();
                        } else if panel == Some(Panel::Settings) {
                            app.draft.directory = paths[0].clone();
                        }
                    }
                    Ok(Ok(_)) => (),
                    _ => app.error = Some(t("picker_error").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Downloader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = if self.panel == Some(Panel::Settings) {
            &self.draft
        } else {
            &self.library.settings
        };
        let p = Palette::new(settings);
        let compact = window.viewport_size().width < px(980.);
        let short = window.viewport_size().height < px(690.);
        let modal = self.panel.is_some();
        row()
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .bg(p.base)
            .text_color(p.ink)
            .text_size(px(14.))
            .on_action(cx.listener(|app, _: &Add, w, cx| {
                if app.panel.is_none() {
                    app.show(Panel::New, w, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Preferences, w, cx| {
                if app.panel.is_none() {
                    app.show(Panel::Settings, w, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &About, w, cx| app.about(false, w, cx)))
            .on_action(cx.listener(|app, _: &CheckUpdates, w, cx| app.about(true, w, cx)))
            .on_action(cx.listener(|app, _: &Find, w, cx| {
                if app.panel.is_none() {
                    let input = match app.filter {
                        Filter::Media => &app.media.input,
                        Filter::Torrents => &app.discovery.input,
                        Filter::Feeds => &app.feeds.search,
                        _ => &app.search,
                    };
                    input.update(cx, |s, cx| s.focus(w, cx));
                }
            }))
            .on_action(cx.listener(|app, _: &FindTorrents, w, cx| {
                if app.panel.is_none() {
                    app.select(Filter::Torrents, w, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &ShowHistory, w, cx| {
                if app.panel.is_none() {
                    app.select(Filter::History, w, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Confirm, w, cx| app.confirm(w, cx)))
            .on_action(cx.listener(|_app, _: &CloseWindow, w, _cx| {
                #[cfg(target_os = "macos")]
                if _app.status_menu.is_some() && status_menu::hide(w, _cx) {
                    return;
                }
                w.remove_window();
            }))
            .capture_key_down(cx.listener(|app, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    if app.panel.is_some() {
                        app.close(w, cx);
                    } else if app.selecting {
                        app.end_selection();
                        cx.notify();
                    } else {
                        app.select(app.filter, w, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .child(self.sidebar(p, compact, cx))
            .child(self.content(p, compact, window.viewport_size().width, cx))
            .when(modal, |root| root.child(self.dialog(p, short, cx)))
            .when_some(self.toast.clone(), |root, value| {
                root.child(
                    center()
                        .absolute()
                        .bottom(px(54.))
                        .left_0()
                        .right_0()
                        .child(
                            row()
                                .max_w(px(620.))
                                .rounded_xl()
                                .shadow_lg()
                                .px_4()
                                .py_2()
                                .bg(rgb(0x21293b))
                                .child(text(value, 13., rgb(0xffffff))),
                        ),
                )
            })
    }
}
