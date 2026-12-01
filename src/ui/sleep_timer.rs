//! Sleep-timer popover.

use eframe::egui;

use std::time::Duration;

use egui::{RichText, Ui};

use crate::core::{PowerAction, SleepTimer};
use crate::timefmt;

use super::actions::Action;
use super::state::TimerChoice;
use super::strings as s;
use super::view::ViewCx;

pub const PRESET_MINUTES: [u32; 4] = [5, 15, 30, 60];
pub const CUSTOM_RANGE: std::ops::RangeInclusive<u32> = 1..=300;
const EXTEND_BY: Duration = Duration::from_secs(300);

/// The timer a popover choice starts.
pub fn timer_for(choice: TimerChoice, custom_minutes: u32) -> SleepTimer {
    let minutes = match choice {
        TimerChoice::EndOfChapter => return SleepTimer::EndOfChapter,
        TimerChoice::Minutes(m) => m,
        TimerChoice::Custom => custom_minutes,
    };
    SleepTimer::Remaining(Duration::from_secs(u64::from(minutes) * 60))
}

pub fn extend_by() -> Duration {
    EXTEND_BY
}

pub fn show(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    ui.set_min_width(240.0);
    ui.label(RichText::new(s::SLEEP_TIMER).strong());
    match cx.player.sleep_timer() {
        SleepTimer::Off => setup(ui, cx),
        SleepTimer::Remaining(left) => running(ui, cx, Some(left)),
        SleepTimer::EndOfChapter => running(ui, cx, None),
    }
    ui.separator();
    power_control(ui, cx);
}

fn setup(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let state = &mut cx.state.sleep;
    for minutes in PRESET_MINUTES {
        let label = timefmt::human_minutes(minutes);
        ui.radio_value(
            &mut state.choice,
            Some(TimerChoice::Minutes(minutes)),
            label,
        );
    }
    ui.radio_value(
        &mut state.choice,
        Some(TimerChoice::EndOfChapter),
        s::END_OF_CHAPTER,
    );
    ui.horizontal(|ui| {
        ui.radio_value(&mut state.choice, Some(TimerChoice::Custom), s::CUSTOM);
        let drag = ui.add(egui::DragValue::new(&mut state.custom_minutes).range(CUSTOM_RANGE));
        if drag.changed() {
            state.choice = Some(TimerChoice::Custom);
        }
        ui.label(timefmt::human_minutes(state.custom_minutes));
    });
    let choice = state.choice;
    let custom = state.custom_minutes;
    let set = ui.add_enabled(choice.is_some(), egui::Button::new(s::SET_TIMER));
    if let (true, Some(choice)) = (set.clicked(), choice) {
        cx.push(Action::SetSleepTimer(timer_for(choice, custom)));
    }
}

fn running(ui: &mut Ui, cx: &mut ViewCx<'_>, left: Option<Duration>) {
    let title = match left {
        Some(left) => timefmt::clock(left, None, true),
        None => s::STOPPING_AFTER_CHAPTER.to_string(),
    };
    ui.heading(title);
    if ui.button(s::PLUS_FIVE_MINUTES).clicked() {
        cx.push(Action::ExtendSleepTimer);
    }
    if left.is_some() && ui.button(s::END_OF_CHAPTER).clicked() {
        cx.push(Action::SetSleepTimer(SleepTimer::EndOfChapter));
    }
    if ui.button(s::CANCEL_TIMER).clicked() {
        cx.push(Action::SetSleepTimer(SleepTimer::Off));
    }
}

fn power_label(action: PowerAction) -> &'static str {
    match action {
        PowerAction::None => s::POWER_NONE,
        PowerAction::Suspend => s::POWER_SUSPEND,
        PowerAction::Shutdown => s::POWER_SHUTDOWN,
    }
}

fn power_control(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    // Apps cannot suspend or power off a phone.
    if cfg!(target_os = "android") {
        return;
    }
    let mut action = cx.player.power_action();
    ui.label(s::POWER_CONTROL);
    // Radio buttons instead of a combo box: a nested popup would close the
    // sleep-timer popover on click.
    ui.horizontal(|ui| {
        for option in [
            PowerAction::None,
            PowerAction::Suspend,
            PowerAction::Shutdown,
        ] {
            ui.radio_value(&mut action, option, power_label(option));
        }
    });
    if action != cx.player.power_action() {
        cx.push(Action::SetPower(action));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_map_to_timers() {
        let mins = |m: u64| SleepTimer::Remaining(Duration::from_secs(m * 60));
        assert_eq!(timer_for(TimerChoice::Minutes(15), 20), mins(15));
        assert_eq!(timer_for(TimerChoice::Custom, 90), mins(90));
        assert_eq!(
            timer_for(TimerChoice::EndOfChapter, 20),
            SleepTimer::EndOfChapter
        );
    }
}
