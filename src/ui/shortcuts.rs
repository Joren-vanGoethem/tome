//! Keyboard shortcuts. Global ones always work; player shortcuts
//! are skipped while a text field has focus or a dialog/search is open.

use eframe::egui;

use egui::{InputState, Key, Modifiers};

use crate::audio::SPEED_STEP;

use super::actions::Action;

pub const VOLUME_STEP: f32 = 0.1;

const GLOBAL: [(Modifiers, Key, Action); 6] = [
    (Modifiers::NONE, Key::BrowserBack, Action::SystemBack),
    (Modifiers::COMMAND, Key::Q, Action::Quit),
    (Modifiers::COMMAND, Key::W, Action::Quit),
    (Modifiers::COMMAND, Key::F, Action::OpenSearch),
    (Modifiers::COMMAND, Key::Comma, Action::OpenPreferences),
    (Modifiers::NONE, Key::F1, Action::OpenAbout),
];

/// Ordered most specific first: Ctrl+arrows before plain arrows.
fn player_bindings() -> [(Modifiers, Key, Action); 13] {
    [
        (Modifiers::COMMAND, Key::ArrowLeft, Action::PreviousChapter),
        (Modifiers::COMMAND, Key::ArrowRight, Action::NextChapter),
        (
            Modifiers::COMMAND,
            Key::ArrowUp,
            Action::ChangeSpeed(SPEED_STEP),
        ),
        (
            Modifiers::COMMAND,
            Key::ArrowDown,
            Action::ChangeSpeed(-SPEED_STEP),
        ),
        (Modifiers::NONE, Key::PageDown, Action::PreviousChapter),
        (Modifiers::NONE, Key::PageUp, Action::NextChapter),
        (Modifiers::NONE, Key::Space, Action::TogglePlayback),
        (Modifiers::NONE, Key::ArrowLeft, Action::Rewind),
        (Modifiers::NONE, Key::ArrowRight, Action::Forward),
        (
            Modifiers::NONE,
            Key::ArrowUp,
            Action::ChangeVolume(VOLUME_STEP),
        ),
        (
            Modifiers::NONE,
            Key::ArrowDown,
            Action::ChangeVolume(-VOLUME_STEP),
        ),
        (Modifiers::NONE, Key::Plus, Action::ChangeSpeed(SPEED_STEP)),
        (
            Modifiers::NONE,
            Key::Minus,
            Action::ChangeSpeed(-SPEED_STEP),
        ),
    ]
}

/// Consumes the shortcut keys pressed this frame and returns their actions.
pub fn collect(input: &mut InputState, player_enabled: bool) -> Vec<Action> {
    let mut actions: Vec<Action> = GLOBAL
        .iter()
        .filter(|(mods, key, _)| input.consume_key(*mods, *key))
        .map(|(_, _, action)| action.clone())
        .collect();
    if !player_enabled {
        return actions;
    }
    for (mods, key, action) in player_bindings() {
        if input.consume_key(mods, key) {
            actions.push(action);
        }
    }
    if input.consume_key(Modifiers::NONE, Key::Equals) {
        actions.push(Action::SetSpeed(1.0));
    }
    actions
}
