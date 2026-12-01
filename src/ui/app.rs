//! The eframe application: per-frame bookkeeping (remote commands, player
//! events, background jobs, MPRIS snapshot) and the page layout.

use eframe::egui;

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use crate::core::{Player, PlayerEvent, SkipConfig};
use crate::db::Database;
use crate::remote::RemoteCommand;
use crate::settings::SettingsStore;
use crate::system::mpris::MprisHandle;

use super::actions::Action;
use super::covers::Covers;
use super::jobs::{JobEvent, Jobs, POLL_INTERVAL};
use super::library_data::Library;
use super::state::{Dialog, Page, UiState};
use super::view::ViewCx;
use super::{
    AppContext, RemoteInbox, detail, dialogs, header, library, player_bar, preferences, search,
    sharing, shortcuts, strings as s, theme, welcome,
};

const MPRIS_COVER: u32 = 256;
/// Upper bound for idle sleeps so external changes eventually show.
const MAX_IDLE: Duration = Duration::from_secs(5);

/// Last known window geometry, saved on exit.
#[derive(Debug, Clone, Copy)]
struct Geometry {
    width: f32,
    height: f32,
    maximized: bool,
}

pub struct TomeApp {
    pub(super) db: Rc<Database>,
    pub(super) db_path: PathBuf,
    pub(super) offline_dir: PathBuf,
    pub(super) settings: SettingsStore,
    pub(super) player: Player,
    pub(super) library: Library,
    pub(super) covers: Covers,
    pub(super) jobs: Jobs,
    pub(super) state: UiState,
    remote: RemoteInbox,
    mpris: Option<MprisHandle>,
    geometry: Geometry,
    /// Kept for [`TomeApp::background_tick`], which runs without a frame.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    ctx: egui::Context,
    /// When progress of a shared book last went to its server.
    pub(super) progress_push: sharing::ProgressPush,
    pub(super) resync: sharing::Resync,
    /// The running share server (Network Sharing preference).
    #[cfg(not(target_os = "android"))]
    pub(super) share: Option<crate::network::server::ShareServer>,
}

impl TomeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, context: AppContext) -> Self {
        let ctx = &cc.egui_ctx;
        theme::install(ctx);
        theme::apply(ctx, context.settings.values.theme);
        context.remote.attach(ctx);
        let values = context.settings.values.clone();
        let mut app = TomeApp {
            covers: Covers::new(
                context.artwork,
                Rc::clone(&context.db),
                values.prefer_external_cover,
            ),
            library: Library::default(),
            db: context.db,
            db_path: context.db_path,
            offline_dir: context.offline_dir,
            settings: context.settings,
            player: context.player,
            jobs: Jobs::default(),
            state: UiState::new(values.first_launch),
            remote: context.remote,
            mpris: context.mpris,
            geometry: Geometry {
                width: values.window_width,
                height: values.window_height,
                maximized: values.window_maximized,
            },
            ctx: ctx.clone(),
            progress_push: sharing::ProgressPush::default(),
            resync: sharing::Resync::new(std::time::Instant::now()),
            #[cfg(not(target_os = "android"))]
            share: None,
        };
        #[cfg(not(target_os = "android"))]
        app.start_sharing();
        app.player.restore_last_played(values.replay, app.skip());
        app.reload_library();
        // Network storages sync at launch: the server's library may have
        // changed while Tome was closed.
        let has_share = app
            .library
            .storages
            .iter()
            .any(|s| crate::network::is_remote(&s.path));
        if values.autoscan || has_share {
            app.start_scan();
            app.state.quiet_scan = !values.autoscan;
        }
        app
    }

    pub(super) fn skip(&self) -> SkipConfig {
        let values = &self.settings.values;
        SkipConfig {
            rewind: Duration::from_secs(u64::from(values.rewind_secs)),
            forward: Duration::from_secs(u64::from(values.forward_secs)),
        }
    }

    pub(super) fn toast(&mut self, message: impl Into<String>) {
        self.state.toasts.push(message);
    }

    /// Logs and shows a failed operation instead of propagating it.
    pub(super) fn report(&mut self, result: anyhow::Result<()>) {
        if let Err(err) = result {
            log::warn!("{err:#}");
            self.toast(format!("{err:#}"));
        }
    }

    pub(super) fn reload_library(&mut self) {
        match Library::load(&self.db) {
            Ok(library) => self.library = library,
            Err(err) => self.report(Err(err.context("cannot read the library"))),
        }
    }

    fn drain_remote(&mut self, ctx: &egui::Context) {
        let commands: Vec<RemoteCommand> = self.remote.commands.try_iter().collect();
        for command in commands {
            match command {
                RemoteCommand::Raise => ctx.send_viewport_cmd(egui::ViewportCommand::Focus),
                RemoteCommand::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                RemoteCommand::SetVolume(_) => {
                    let skip = self.skip();
                    self.player.handle_remote(command, skip);
                    self.persist_volume();
                }
                other => {
                    let skip = self.skip();
                    self.player.handle_remote(other, skip);
                }
            }
        }
    }

    pub(super) fn persist_volume(&mut self) {
        let volume = self.player.volume();
        self.settings.update(|s| s.volume = volume);
    }

    fn on_player_event(&mut self, ctx: &egui::Context, event: PlayerEvent) {
        match event {
            PlayerEvent::ChapterChanged { .. } => self.reload_library(),
            PlayerEvent::BookFinished(id) => {
                let name = self
                    .library
                    .book(id)
                    .map(|b| b.name.clone())
                    .unwrap_or_default();
                self.toast(format!("{}: {name}", s::BOOK_FINISHED));
                self.reload_library();
            }
            PlayerEvent::FileNotFound { chapter, path } => {
                self.state.dialog = Some(Dialog::FileNotFound {
                    chapter,
                    path,
                    typed: String::new(),
                });
            }
            PlayerEvent::Error(message) => self.toast(message),
            PlayerEvent::SleepTimerFinished { quit } => {
                if quit {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn on_job_event(&mut self, event: JobEvent) {
        match event {
            JobEvent::ScanFinished(report) => {
                if !std::mem::take(&mut self.state.quiet_scan) {
                    for message in &report.unreachable {
                        self.toast(message.clone());
                    }
                }
                self.covers.invalidate();
                self.player.reload_book();
                self.reload_library();
                if !report.failed.is_empty() {
                    self.toast(format!(
                        "{} {}",
                        report.failed.len(),
                        s::IMPORT_FAILED_SUFFIX
                    ));
                }
            }
            JobEvent::ScanFailed(message) | JobEvent::CopyFailed(message) => self.toast(message),
            JobEvent::CopyFinished => self.start_scan(),
            JobEvent::OfflineFinished(_) => {
                // The player keeps its own copy of the book; refresh it so
                // the next chapter plays from the downloaded files.
                self.player.reload_book();
                self.reload_library();
            }
            JobEvent::OfflineFailed(message) => {
                self.toast(message);
                self.reload_library();
            }
            JobEvent::Picked(purpose, path) => self.on_picked(purpose, path),
            event @ (JobEvent::Discovered(_)
            | JobEvent::Connected { .. }
            | JobEvent::ConnectFailed(_)) => self.on_network_event(event),
        }
    }

    /// Writes the MPRIS snapshot (swap + cover) and notifies the server.
    fn publish_now_playing(&mut self) {
        let mut now = self.player.now_playing();
        if self.settings.values.swap_author_reader {
            std::mem::swap(&mut now.author, &mut now.reader);
        }
        now.cover_path = self
            .player
            .book()
            .and_then(|book| self.covers.path(book, MPRIS_COVER));
        if let Ok(mut shared) = self.remote.now_playing.write() {
            *shared = now;
        }
        if let Some(mpris) = &self.mpris {
            mpris.refresh();
        }
    }

    fn track_window(&mut self, ctx: &egui::Context) {
        if crate::system::compositor_manages_geometry() {
            return;
        }
        let (rect, maximized) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().maximized));
        self.geometry.maximized = maximized.unwrap_or(self.geometry.maximized);
        if let (Some(rect), false) = (rect, self.geometry.maximized) {
            self.geometry.width = rect.width();
            self.geometry.height = rect.height();
        }
    }

    /// Everything that must keep running while no frame is drawn: remote
    /// commands, player events (chapter changes, saved progress), jobs.
    fn tick(&mut self, ctx: &egui::Context) {
        self.drain_remote(ctx);
        for event in self.player.update() {
            self.on_player_event(ctx, event);
        }
        for event in self.jobs.poll() {
            self.on_job_event(event);
        }
        self.push_progress_if_due();
        self.publish_now_playing();
    }

    /// Runs [`Self::tick`] while Android has taken the window away (screen
    /// off, app in the background); returns how long until the next tick.
    #[cfg(target_os = "android")]
    pub(super) fn background_tick(&mut self) -> Duration {
        let ctx = self.ctx.clone();
        self.tick(&ctx);
        self.next_wakeup()
    }

    pub(super) fn next_wakeup(&self) -> Duration {
        let mut next = self.player.next_update_in().min(MAX_IDLE);
        if self.jobs.is_running() {
            next = next.min(POLL_INTERVAL);
        }
        if let Some(expiry) = self.state.toasts.next_expiry() {
            next = next.min(expiry);
        }
        next
    }

    fn shortcuts(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let modal = self.state.blocks_shortcuts() || self.jobs.picker_open();
        let player_enabled = !modal && !ctx.egui_wants_keyboard_input();
        ctx.input_mut(|input| shortcuts::collect(input, player_enabled))
    }

    fn dropped_files(ctx: &egui::Context) -> Option<Action> {
        let (hovering, dropped) = ctx.input(|i| {
            let dropped: Vec<PathBuf> = i
                .raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect();
            (!i.raw.hovered_files.is_empty(), dropped)
        });
        if hovering {
            library::drop_overlay(ctx);
        }
        (!dropped.is_empty()).then_some(Action::DropFiles(dropped))
    }

    fn render(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> Vec<Action> {
        let toasts = self.state.toasts.live();
        let mut cx = ViewCx {
            library: &self.library,
            settings: &self.settings.values,
            player: &self.player,
            busy: self.jobs.busy(),
            locked: self.jobs.is_busy(),
            covers: &mut self.covers,
            state: &mut self.state,
            actions: Vec::new(),
        };
        layout(ui, &mut cx);
        dialogs::show(ctx, &mut cx);
        if cx.state.preferences.open {
            preferences::show(ctx, &mut cx);
        }
        dialogs::toasts(ctx, &toasts);
        cx.actions
    }
}

fn layout(ui: &mut egui::Ui, cx: &mut ViewCx<'_>) {
    let has_library = !cx.library.storages.is_empty();
    safe_area(ui);
    egui::Panel::top("tome-header").show(ui, |ui| header::show(ui, cx, has_library));
    if cx.state.search.open {
        egui::Panel::top("tome-search").show(ui, |ui| search::bar(ui, cx));
    }
    if cx.player.book().is_some() {
        egui::Panel::bottom("tome-player").show(ui, |ui| player_bar::show(ui, cx));
    }
    egui::CentralPanel::default().show(ui, |ui| central(ui, cx, has_library));
}

/// The root `Ui` spans the whole window, but the safe area's edges
/// (Android's status bar, navigation bar and keyboard) must stay clear;
/// plain panels reserve them. Nothing is reserved on the desktop.
fn safe_area(ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let (viewport, content) = (ctx.viewport_rect(), ctx.content_rect());
    let top = content.top() - viewport.top();
    let bottom = viewport.bottom() - content.bottom();
    let frame = egui::Frame::NONE.fill(ui.visuals().panel_fill);
    for (panel, size) in [
        (egui::Panel::top("tome-safe-top"), top),
        (egui::Panel::bottom("tome-safe-bottom"), bottom),
    ] {
        if size <= 0.0 {
            continue;
        }
        panel
            .frame(frame)
            .show_separator_line(false)
            .resizable(false)
            .exact_size(size)
            .show(ui, |_| {});
    }
}

fn central(ui: &mut egui::Ui, cx: &mut ViewCx<'_>, has_library: bool) {
    if !has_library {
        welcome::show(ui, cx);
        return;
    }
    if cx.busy.is_some() && cx.library.books.is_empty() {
        welcome::importing(ui, cx);
        return;
    }
    if cx.state.search.open {
        search::results(ui, cx);
        return;
    }
    let Page::Detail(id) = cx.state.page else {
        library::show(ui, cx);
        return;
    };
    let library = cx.library;
    match library.book(id) {
        Some(book) => detail::show(ui, cx, book),
        None => cx.push(Action::Back),
    }
}

impl eframe::App for TomeApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
        self.resync_on_focus(ctx);
        self.track_window(ctx);
        ctx.request_repaint_after(self.next_wakeup());
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.covers.begin_frame();
        let mut actions = self.shortcuts(&ctx);
        actions.extend(self.render(ui, &ctx));
        actions.extend(Self::dropped_files(&ctx));
        if let Some(event) = self.jobs.show_browser(&ctx) {
            self.on_job_event(event);
        }
        for action in actions {
            self.apply(&ctx, action);
        }
        if self.covers.wants_repaint() {
            ctx.request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let geometry = self.geometry;
        self.settings.update(|s| {
            s.window_width = geometry.width;
            s.window_height = geometry.height;
            s.window_maximized = geometry.maximized;
        });
        if self.player.is_playing() {
            self.player.pause();
        }
    }
}
