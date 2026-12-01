//! Background work owned by the UI: scans, drag-and-drop copies, offline
//! copies and file pickers (rfd runs on its own thread so a slow or missing
//! portal never blocks rendering; Android uses the built-in browser).

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Receiver, TryRecvError};

use crate::import::{self, CopyEvent, ScanEvent, ScanReport};
use crate::model::BookId;
use crate::network::{self, discovery::Found};
use crate::offline::{self, OfflineEvent};

use super::actions::PickPurpose;
use super::folder_browser::{self, FolderBrowser, Outcome};
use super::strings as s;

/// How often running jobs are polled when nothing else wakes the UI.
pub const POLL_INTERVAL: Duration = Duration::from_millis(150);
/// How long discovery waits for servers to answer.
const DISCOVERY_WAIT: Duration = Duration::from_millis(1500);

/// A finished piece of background work the app must react to.
#[derive(Debug, Clone, PartialEq)]
pub enum JobEvent {
    ScanFinished(ScanReport),
    ScanFailed(String),
    CopyFinished,
    CopyFailed(String),
    OfflineFinished(BookId),
    OfflineFailed(String),
    Picked(PickPurpose, PathBuf),
    /// Discovery finished with these servers.
    Discovered(Vec<Found>),
    /// The share answered; the payload is its URL and name.
    Connected {
        url: String,
        name: String,
    },
    ConnectFailed(String),
}

/// What the header's background-work popover shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Busy {
    pub message: String,
    pub progress: f32,
}

struct OfflineJob {
    book: BookId,
    title: String,
    progress: f32,
    events: Receiver<OfflineEvent>,
}

#[derive(Default)]
pub struct Jobs {
    scan: Option<(Receiver<ScanEvent>, f32)>,
    copy: Option<(Receiver<CopyEvent>, f32)>,
    offline: Vec<OfflineJob>,
    picker: Option<(PickPurpose, Receiver<Option<PathBuf>>)>,
    browser: Option<FolderBrowser>,
    /// Discovery and connection attempts; each ends in one event.
    network: Vec<Receiver<JobEvent>>,
}

fn drain<T>(events: &Receiver<T>) -> (Vec<T>, bool) {
    let mut out = Vec::new();
    loop {
        match events.try_recv() {
            Ok(event) => out.push(event),
            Err(TryRecvError::Empty) => return (out, false),
            Err(TryRecvError::Disconnected) => return (out, true),
        }
    }
}

#[cfg(target_os = "android")]
fn run_picker(_purpose: &PickPurpose) -> Option<PathBuf> {
    None
}

#[cfg(not(target_os = "android"))]
fn run_picker(purpose: &PickPurpose) -> Option<PathBuf> {
    let dialog = rfd::FileDialog::new();
    let PickPurpose::Locate { extension, .. } = purpose else {
        return dialog.pick_folder();
    };
    let dialog = match extension {
        Some(ext) => dialog.add_filter(ext.as_str(), &[ext.as_str()]),
        None => dialog,
    };
    let audio: Vec<&str> = import::AUDIO_EXTENSIONS.to_vec();
    dialog.add_filter("audio", &audio).pick_file()
}

impl Jobs {
    pub fn is_scanning(&self) -> bool {
        self.scan.is_some()
    }

    /// Storage settings and offline toggles are locked while true.
    pub fn is_busy(&self) -> bool {
        self.scan.is_some() || self.copy.is_some() || !self.offline.is_empty()
    }

    pub fn is_running(&self) -> bool {
        self.is_busy() || self.picker_open() || !self.network.is_empty()
    }

    pub fn picker_open(&self) -> bool {
        self.picker.is_some() || self.browser.is_some()
    }

    pub fn busy(&self) -> Option<Busy> {
        if let Some((_, progress)) = &self.scan {
            return Some(Busy {
                message: s::WORK_SCANNING.into(),
                progress: *progress,
            });
        }
        if let Some((_, progress)) = &self.copy {
            return Some(Busy {
                message: s::WORK_COPYING.into(),
                progress: *progress,
            });
        }
        self.offline.first().map(|job| Busy {
            message: format!("{} {}", s::WORK_COPYING_BOOK, job.title),
            progress: job.progress,
        })
    }

    pub fn start_scan(&mut self, db_path: PathBuf, roots: Vec<PathBuf>) {
        if self.scan.is_some() {
            return;
        }
        self.scan = Some((import::spawn_scan(db_path, roots), 0.0));
    }

    pub fn start_copy(&mut self, sources: Vec<PathBuf>, destination: PathBuf) {
        self.copy = Some((import::spawn_copy(sources, destination), 0.0));
    }

    pub fn start_offline(
        &mut self,
        db_path: PathBuf,
        offline_dir: PathBuf,
        book: BookId,
        title: String,
    ) {
        if self.offline.iter().any(|job| job.book == book) {
            return;
        }
        let events = offline::spawn_make_offline(db_path, offline_dir, book);
        self.offline.push(OfflineJob {
            book,
            title,
            progress: 0.0,
            events,
        });
    }

    /// Opens a native picker on a thread. Ignored while one is open.
    pub fn start_picker(&mut self, purpose: PickPurpose) {
        if self.picker_open() {
            return;
        }
        if folder_browser::is_builtin() {
            self.browser = Some(FolderBrowser::new(purpose));
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        let job = purpose.clone();
        let spawned = thread::Builder::new()
            .name("tome-picker".into())
            .spawn(move || {
                let _ = tx.send(run_picker(&job));
            });
        match spawned {
            Ok(_) => self.picker = Some((purpose, rx)),
            Err(err) => log::warn!("cannot start the file picker: {err}"),
        }
    }

    /// Broadcasts for share servers on a thread.
    pub fn start_discovery(&mut self) {
        self.spawn_network("tome-discovery", || {
            let found = network::discovery::search(DISCOVERY_WAIT)
                .map_err(|e| log::warn!("discovery: {e}"))
                .unwrap_or_default();
            JobEvent::Discovered(found)
        });
    }

    /// Fetches the share's library once to check address and key.
    pub fn start_connect(&mut self, url: String) {
        self.spawn_network(
            "tome-connect",
            move || match network::client::fetch_library(&url) {
                Ok(library) => JobEvent::Connected {
                    url,
                    name: library.name,
                },
                Err(e) => JobEvent::ConnectFailed(format!("{e:#}")),
            },
        );
    }

    fn spawn_network(&mut self, name: &str, work: impl FnOnce() -> JobEvent + Send + 'static) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let spawned = thread::Builder::new().name(name.into()).spawn(move || {
            let _ = tx.send(work());
        });
        match spawned {
            Ok(_) => self.network.push(rx),
            Err(err) => log::warn!("cannot start {name}: {err}"),
        }
    }

    fn poll_network(&mut self, out: &mut Vec<JobEvent>) {
        self.network.retain(|rx| match rx.try_recv() {
            Ok(event) => {
                out.push(event);
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
    }

    /// Closes the built-in browser; false when it was not open.
    pub fn close_browser(&mut self) -> bool {
        self.browser.take().is_some()
    }

    /// Draws the built-in browser, if open; returns the pick once made.
    pub fn show_browser(&mut self, ctx: &eframe::egui::Context) -> Option<JobEvent> {
        let browser = self.browser.as_mut()?;
        let picked = match browser.show(ctx) {
            Outcome::Open => return None,
            Outcome::Cancelled => None,
            Outcome::Picked(path) => Some(JobEvent::Picked(browser.purpose.clone(), path)),
        };
        self.browser = None;
        picked
    }

    /// Collects finished work since the last call.
    pub fn poll(&mut self) -> Vec<JobEvent> {
        let mut out = Vec::new();
        self.poll_scan(&mut out);
        self.poll_copy(&mut out);
        self.poll_offline(&mut out);
        self.poll_picker(&mut out);
        self.poll_network(&mut out);
        out
    }

    fn poll_scan(&mut self, out: &mut Vec<JobEvent>) {
        let Some((events, progress)) = &mut self.scan else {
            return;
        };
        let (events, closed) = drain(events);
        let mut done = closed;
        for event in events {
            match event {
                ScanEvent::Progress(p) => *progress = p,
                ScanEvent::Finished(report) => {
                    out.push(JobEvent::ScanFinished(report));
                    done = true;
                }
                ScanEvent::Failed(message) => {
                    out.push(JobEvent::ScanFailed(message));
                    done = true;
                }
            }
        }
        if done {
            self.scan = None;
        }
    }

    fn poll_copy(&mut self, out: &mut Vec<JobEvent>) {
        let Some((events, progress)) = &mut self.copy else {
            return;
        };
        let (events, closed) = drain(events);
        let mut done = closed;
        for event in events {
            match event {
                CopyEvent::Progress(p) => *progress = p,
                CopyEvent::Finished => {
                    out.push(JobEvent::CopyFinished);
                    done = true;
                }
                CopyEvent::Failed(message) => {
                    out.push(JobEvent::CopyFailed(message));
                    done = true;
                }
            }
        }
        if done {
            self.copy = None;
        }
    }

    fn poll_offline(&mut self, out: &mut Vec<JobEvent>) {
        self.offline.retain_mut(|job| {
            let (events, closed) = drain(&job.events);
            let mut keep = !closed;
            for event in events {
                match event {
                    OfflineEvent::Progress { fraction, .. } => job.progress = fraction,
                    OfflineEvent::Finished(book) => {
                        out.push(JobEvent::OfflineFinished(book));
                        keep = false;
                    }
                    OfflineEvent::Failed { message, .. } => {
                        out.push(JobEvent::OfflineFailed(message));
                        keep = false;
                    }
                }
            }
            keep
        });
    }

    fn poll_picker(&mut self, out: &mut Vec<JobEvent>) {
        let Some((purpose, rx)) = &self.picker else {
            return;
        };
        let picked = match rx.try_recv() {
            Ok(picked) => picked,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        if let Some(path) = picked {
            out.push(JobEvent::Picked(purpose.clone(), path));
        }
        self.picker = None;
    }
}
