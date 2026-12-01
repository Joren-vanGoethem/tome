//! Transient UI state: current page, open dialog, text buffers, toasts.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::model::{BookId, ChapterId, StorageId};

use super::library_filter::LibraryView;

const TOAST_LIFETIME: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Library,
    Detail(BookId),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Dialog {
    ConfirmRemove(BookId),
    FileNotFound {
        chapter: ChapterId,
        path: PathBuf,
        typed: String,
    },
    About,
    /// Author/reader editor; the buffers hold the names as shown.
    EditPeople {
        book: BookId,
        author: String,
        reader: String,
    },
}

#[derive(Debug, Default)]
pub struct SearchState {
    pub open: bool,
    pub query: String,
    pub focus_pending: bool,
}

#[derive(Debug, Default)]
pub struct WelcomeState {
    pub create_default: bool,
    pub typed: String,
}

#[derive(Debug, Default)]
pub struct PreferencesState {
    pub open: bool,
    pub new_storage: String,
    /// Storage being re-pointed and the typed new path.
    pub rebase: Option<(StorageId, String)>,
}

/// Choices of the sleep-timer popover while no timer runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerChoice {
    Minutes(u32),
    Custom,
    EndOfChapter,
}

#[derive(Debug)]
pub struct SleepTimerState {
    pub choice: Option<TimerChoice>,
    pub custom_minutes: u32,
}

impl Default for SleepTimerState {
    fn default() -> Self {
        SleepTimerState {
            choice: None,
            custom_minutes: 20,
        }
    }
}

#[derive(Debug, Default)]
pub struct Toasts {
    items: Vec<(String, Instant)>,
}

impl Toasts {
    pub fn push(&mut self, message: impl Into<String>) {
        self.items.push((message.into(), Instant::now()));
    }

    /// Drops expired toasts and returns the live messages.
    pub fn live(&mut self) -> Vec<String> {
        self.items.retain(|(_, at)| at.elapsed() < TOAST_LIFETIME);
        self.items.iter().map(|(text, _)| text.clone()).collect()
    }

    /// Time until the oldest toast expires.
    pub fn next_expiry(&self) -> Option<Duration> {
        self.items
            .iter()
            .map(|(_, at)| TOAST_LIFETIME.saturating_sub(at.elapsed()))
            .min()
    }
}

#[derive(Debug, Default)]
pub struct UiState {
    pub page: Page,
    pub view: LibraryView,
    pub selected_name: Option<String>,
    pub search: SearchState,
    pub dialog: Option<Dialog>,
    pub preferences: PreferencesState,
    pub welcome: WelcomeState,
    pub sleep: SleepTimerState,
    pub toasts: Toasts,
    /// Seek-bar value while dragging (applied on release).
    pub seek_preview: Option<f32>,
}

impl UiState {
    pub fn new(first_launch: bool) -> Self {
        let mut state = UiState::default();
        state.welcome.create_default = first_launch;
        state
    }

    /// Non-global shortcuts are disabled while one of these is open.
    pub fn blocks_shortcuts(&self) -> bool {
        self.dialog.is_some() || self.preferences.open || self.search.open
    }
}
