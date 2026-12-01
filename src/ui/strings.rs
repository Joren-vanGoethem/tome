//! User-visible strings, kept in one place so repeated texts stay consistent.

pub const APP_NAME: &str = "Tome";

// Views and navigation
pub const VIEW_RECENT: &str = "Recent";
pub const VIEW_AUTHOR: &str = "Author";
pub const VIEW_READER: &str = "Reader";
pub const ALL: &str = "All";
pub const BACK: &str = "Back";
pub const SEARCH: &str = "Search";
pub const MAIN_MENU: &str = "Main Menu";

// Welcome / import
pub const WELCOME_TITLE: &str = "Welcome to Tome";
#[cfg(not(target_os = "android"))]
pub const WELCOME_TEXT: &str =
    "Select a folder with your audiobooks, or drop them onto this window.";
#[cfg(target_os = "android")]
pub const WELCOME_TEXT: &str = "Select the folder on your phone that holds your audiobooks.";
pub const SELECT_FOLDER: &str = "Select Folder";
pub const CREATE_DEFAULT_DIR: &str = "Create Default Audiobooks Directory";
pub const USE_DEFAULT_DIR_ONLY: &str = "Done";
#[cfg(not(target_os = "android"))]
pub const TYPE_PATH_HINT: &str = "…or type a folder path, e.g. /home/me/Audiobooks";
#[cfg(target_os = "android")]
pub const TYPE_PATH_HINT: &str = "…or type a path, e.g. /sdcard/Audiobooks";
pub const ADD: &str = "Add";
pub const DROP_HINT: &str = "Drop audiobooks here…";
pub const IMPORTING_TITLE: &str = "Importing…";
pub const IMPORTING_TEXT: &str = "Tome is reading your audiobooks. This can take a moment.";

// Library
pub const NO_RECENT_TITLE: &str = "Nothing Played Yet";
pub const NO_RECENT_TEXT: &str = "Pick a book from the Author or Reader tab to start listening.";
pub const NO_BOOKS: &str = "No books match this filter.";
pub const MARK_READ: &str = "Mark as Read";
pub const MARK_UNREAD: &str = "Mark as Unread";
pub const REMOVE_FROM_RECENTS: &str = "Remove from Recents";
pub const OPEN_IN_FILES: &str = "Open in Files";
pub const EDIT_PEOPLE: &str = "Edit Author and Reader…";
pub const EDIT_PEOPLE_TITLE: &str = "Edit Author and Reader";
pub const EDIT_PEOPLE_HINT: &str = "Separate several names with a comma. Tome keeps these names when it rescans; \
     your audio files are not changed.";
pub const AUTHOR_LABEL: &str = "Author";
pub const READER_LABEL: &str = "Reader";
pub const SWAP_FIELDS: &str = "Swap Author and Reader";
pub const RESET_TO_TAGS: &str = "Reset to Tags";
pub const RESET_TO_TAGS_HINT: &str = "Show the names from the audio files again";
pub const SAVE: &str = "Save";
pub const REMOVE_FROM_LIBRARY: &str = "Remove from Library";
pub const PLAY: &str = "Play";
pub const PAUSE: &str = "Pause";

// Search
pub const SEARCH_HINT: &str = "Search books, authors and readers";
pub const NO_RESULTS: &str = "Nothing matches your search";
pub const GROUP_BOOK: &str = "Book";
pub const GROUP_AUTHOR: &str = "Author";
pub const GROUP_READER: &str = "Reader";

// Detail
pub const START: &str = "Start";
pub const RESUME: &str = "Resume";
pub const CHAPTERS: &str = "Chapters";
pub const FILE_NOT_FOUND: &str = "File not Found";
pub const MISSING_FILES_BANNER: &str = "Tome cannot find some files of this book.";
pub const AVAILABLE_OFFLINE: &str = "Available Offline";
pub const REMAINING_SUFFIX: &str = "remaining";
pub const LAST_PLAYED_PREFIX: &str = "Last played";

// Player bar
pub const REWIND: &str = "Rewind";
pub const FORWARD: &str = "Forward";
pub const PLAYBACK_SPEED: &str = "Playback Speed";
pub const VOLUME: &str = "Volume";
pub const SLEEP_TIMER: &str = "Sleep Timer";

// Sleep timer
pub const END_OF_CHAPTER: &str = "End of Chapter";
pub const CUSTOM: &str = "Custom";
pub const SET_TIMER: &str = "Set Timer";
pub const PLUS_FIVE_MINUTES: &str = "+ 5 minutes";
pub const CANCEL_TIMER: &str = "Cancel Timer";
pub const STOPPING_AFTER_CHAPTER: &str = "Stops at the end of this chapter";
pub const POWER_CONTROL: &str = "When the timer ends";
pub const POWER_NONE: &str = "None";
pub const POWER_SUSPEND: &str = "Suspend";
pub const POWER_SHUTDOWN: &str = "Shutdown";

// Header menu
pub const SCAN_LIBRARY: &str = "Scan Library";
pub const HIDE_UNAVAILABLE: &str = "Hide unavailable books";
pub const PREFERENCES: &str = "Preferences";
pub const ABOUT: &str = "About Tome";
pub const QUIT: &str = "Quit";

// Background work
pub const WORK_SCANNING: &str = "Scanning your library";
pub const WORK_COPYING: &str = "Copying new files…";
pub const WORK_COPYING_BOOK: &str = "Copying";

// Dialogs
pub const CANCEL: &str = "Cancel";
pub const REMOVE: &str = "Remove";
pub const CLOSE: &str = "Close";
pub const LOCATE: &str = "Locate";
pub const BROWSE: &str = "Browse…";

// Network sharing
pub const CONNECT_COMPUTER: &str = "Connect to a Computer…";
pub const CONNECT_TITLE: &str = "Connect to a Computer";
pub const CONNECT_TEXT: &str = "On the computer, open Tome's Preferences and turn on Network Sharing. Then pick the computer below, or type the address and access key it shows.";
pub const CONNECT_SEARCHING: &str = "Looking for computers…";
pub const CONNECT_NONE_FOUND: &str = "No computer found. Type its address instead.";
pub const CONNECT_SEARCH_AGAIN: &str = "Search Again";
pub const CONNECT_ADDRESS: &str = "Address";
pub const CONNECT_ADDRESS_HINT: &str = "e.g. 192.168.1.5";
pub const CONNECT_KEY: &str = "Access key";
pub const CONNECT_KEY_HINT: &str = "e.g. K7QX-M2PA";
pub const CONNECT: &str = "Connect";
pub const CONNECTING: &str = "Connecting…";
pub const CONNECTED_TO: &str = "Connected to";
pub const NETWORK_STORAGE: &str = "Network";
#[cfg(not(target_os = "android"))]
pub const PREF_SHARING: &str = "Network Sharing";
#[cfg(not(target_os = "android"))]
pub const PREF_SHARE_LIBRARY: &str = "Share this library on the local network";
#[cfg(not(target_os = "android"))]
pub const PREF_SHARE_HINT: &str = "Phones and other computers running Tome can then play your books. Anyone with the access key can listen.";
#[cfg(not(target_os = "android"))]
pub const PREF_SHARE_ADDRESS: &str = "Address";
#[cfg(not(target_os = "android"))]
pub const PREF_SHARE_KEY: &str = "Access key";
#[cfg(not(target_os = "android"))]
pub const PREF_NEW_KEY: &str = "New Access Key";
#[cfg(not(target_os = "android"))]
pub const PREF_NEW_KEY_HINT: &str = "Devices that use the old key must connect again.";

// Built-in folder browser
pub const CHOOSE_FOLDER: &str = "Choose a Folder";
pub const CHOOSE_FILE: &str = "Choose a File";
pub const FOLDER_UP: &str = "Up";
pub const FOLDER_EMPTY: &str = "No folders here.";
pub const USE_FOLDER: &str = "Use This Folder";
pub const CANNOT_OPEN_FOLDER: &str = "Cannot open this folder";
pub const STORAGE_ACCESS_HINT: &str =
    "Tome can only see audio files. Allow access to all files to show covers and every folder.";
pub const STORAGE_ACCESS_GRANT: &str = "Allow Access to All Files";
pub const REMOVE_BOOK_TITLE: &str = "Remove This Book?";
pub const REMOVE_BOOK_TEXT: &str =
    "The book is hidden while its files exist, and deleted from the library otherwise.";
pub const FILE_NOT_FOUND_TITLE: &str = "File not Found";
pub const FILE_NOT_FOUND_TEXT: &str = "Tome cannot find this file. Locate it to keep listening.";
pub const LOCATE_HINT: &str = "Type the new path of the file";
pub const ABOUT_TEXT: &str = "An audiobook player for Wayland and Hyprland.";
pub const ABOUT_PRIVACY: &str = "Tome sends no telemetry.";

// Preferences
pub const PREF_TAGS: &str = "Tags";
pub const PREF_SWAP: &str = "Swap Author and Reader";
pub const PREF_SWAP_HINT: &str = "Use this when tags store the reader as the author";
pub const PREF_PLAYBACK: &str = "Playback";
pub const PREF_REPLAY: &str = "Replay";
pub const PREF_REPLAY_HINT: &str =
    "Rewind a little when Tome starts, so you hear where you left off";
pub const PREF_REWIND: &str = "Rewind Duration (seconds)";
pub const PREF_FORWARD: &str = "Forward Duration (seconds)";
pub const PREF_APPEARANCE: &str = "Appearance";
pub const THEME_SYSTEM: &str = "System";
pub const THEME_LIGHT: &str = "Light";
pub const THEME_DARK: &str = "Dark";
pub const PREF_ARTWORK: &str = "Artwork";
pub const PREF_PREFER_EXTERNAL: &str = "Prefer cover images in the book folder";
pub const PREF_LOCATIONS: &str = "Storage Locations";
pub const PREF_ADD_STORAGE: &str = "Add Storage";
pub const PREF_EXTERNAL: &str = "External drive";
pub const PREF_SET_DEFAULT: &str = "Set as Default";
pub const PREF_DEFAULT: &str = "Default";
pub const PREF_CHANGE_PATH: &str = "Change Location";
pub const PREF_LOCKED: &str = "Storage settings are locked while background work runs.";

// Toasts and errors
pub const NO_DEFAULT_STORAGE: &str = "Add a library folder before dropping audiobooks.";
pub const NOT_A_FOLDER: &str = "Not an existing absolute folder:";
pub const NO_STORAGE_ONLINE: &str = "No library folder is available to scan.";
pub const BOOK_FINISHED: &str = "Finished";
pub const IMPORT_FAILED_SUFFIX: &str = "file(s) could not be imported.";
pub const OPEN_FAILED: &str = "Cannot open the file manager:";
