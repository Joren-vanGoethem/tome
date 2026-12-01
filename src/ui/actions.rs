//! Everything a view can ask for. Views only push actions; the app applies
//! them after rendering, so render code stays free of side effects.

use std::path::PathBuf;
use std::time::Duration;

use crate::core::{PowerAction, SleepTimer};
use crate::model::{BookId, ChapterId, StorageId};
use crate::settings::Theme;

use super::library_filter::LibraryView;

/// What a folder/file picker result is for.
#[derive(Debug, Clone, PartialEq)]
pub enum PickPurpose {
    WelcomeFolder {
        create_default: bool,
    },
    AddStorage,
    RebaseStorage(StorageId),
    Locate {
        chapter: ChapterId,
        extension: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    // Navigation
    OpenDetail(BookId),
    Back,
    /// Android's back gesture: closes the topmost layer, then backgrounds.
    SystemBack,
    SelectView(LibraryView),
    SelectName(Option<String>),
    /// Search result click on an author/reader name.
    ShowName(LibraryView, String),
    OpenSearch,
    CloseSearch,
    OpenPreferences,
    OpenAbout,
    CloseDialog,
    Quit,

    // Library
    PlayPauseBook(BookId),
    PlayChapter(BookId, ChapterId),
    SetRead(BookId, bool),
    RemoveFromRecents(BookId),
    OpenInFiles(BookId),
    AskRemoveBook(BookId),
    EditPeople(BookId),
    /// Names as shown in the dialog (before undoing swap-author-reader).
    SaveBookPeople {
        book: BookId,
        author: String,
        reader: String,
    },
    ResetBookPeople(BookId),
    RemoveBook(BookId),
    SetOffline(BookId, bool),
    Scan,
    SetHideOffline(bool),
    DropFiles(Vec<PathBuf>),
    FinishWelcome {
        create_default: bool,
        folder: Option<PathBuf>,
    },

    // Player
    TogglePlayback,
    Rewind,
    Forward,
    NextChapter,
    PreviousChapter,
    Seek(Duration),
    SetSpeed(f32),
    ChangeSpeed(f32),
    SetVolume(f32),
    ChangeVolume(f32),
    SetSleepTimer(SleepTimer),
    ExtendSleepTimer,
    SetPower(PowerAction),

    // Preferences
    SetSwap(bool),
    SetReplay(bool),
    SetRewindSecs(u32),
    SetForwardSecs(u32),
    SetPreferExternal(bool),
    SetTheme(Theme),
    AddStorage(PathBuf),
    SetDefaultStorage(StorageId),
    SetStorageExternal(StorageId, bool),
    RebaseStorage(StorageId, PathBuf),
    RemoveStorage(StorageId),

    // Files
    Pick(PickPurpose),
    /// Opens the "Connect to a Computer" dialog and searches the network.
    OpenConnect,
    SearchServers,
    /// Tries the typed address and key; success adds a network storage.
    ConnectShare {
        address: String,
        key: String,
    },
    /// Turns library sharing on or off (desktop).
    #[cfg(not(target_os = "android"))]
    SetSharing(bool),
    #[cfg(not(target_os = "android"))]
    NewShareKey,
    Relocate(ChapterId, PathBuf),
}
