//! The player's side effects outside the process: the audio engine, the
//! logind sleep inhibitor and the sleep timer's power action.
//! Behind a trait so the player logic can be tested with a fake.

use std::thread;

use crossbeam_channel::Receiver;

use super::PowerAction;
use crate::audio::{Engine, EngineCommand, EngineEvent};
use crate::system::inhibit::SleepInhibitor;

pub(crate) trait Host {
    fn send(&self, command: EngineCommand);
    /// Holds the sleep inhibitor iff `active`; called every update.
    fn set_inhibit(&mut self, active: bool);
    /// Requests the power action without blocking the caller.
    fn power(&self, action: PowerAction);
}

/// The real engine plus desktop integration.
pub(crate) struct SystemHost {
    engine: Engine,
    inhibitor: SleepInhibitor,
}

impl SystemHost {
    pub(crate) fn spawn() -> (Self, Receiver<EngineEvent>) {
        let (engine, events) = Engine::spawn();
        let host = Self {
            engine,
            inhibitor: SleepInhibitor::new(),
        };
        (host, events)
    }
}

impl Host for SystemHost {
    fn send(&self, command: EngineCommand) {
        self.engine.send(command);
    }

    fn set_inhibit(&mut self, active: bool) {
        self.inhibitor.set_active(active);
    }

    fn power(&self, action: PowerAction) {
        let method = match action {
            PowerAction::None => return,
            PowerAction::Suspend => "Suspend",
            PowerAction::Shutdown => "PowerOff",
        };
        let spawned = thread::Builder::new()
            .name("tome-power".into())
            .spawn(move || {
                if let Err(error) = call_logind(method) {
                    log::error!("sleep timer power action failed: {error:#}");
                }
            });
        if let Err(error) = spawned {
            log::error!("cannot start the power action thread: {error}");
        }
    }
}

/// `org.freedesktop.login1.Manager.<method>(interactive = true)`. Shutdown
/// also goes through logind (no GNOME session manager on Hyprland).
#[cfg(not(target_os = "android"))]
fn call_logind(method: &str) -> anyhow::Result<()> {
    use anyhow::Context;
    use zbus::blocking::{Connection, Proxy};

    // Same logind endpoint as `system::inhibit` (its constants are private there).
    const LOGIND_DESTINATION: &str = "org.freedesktop.login1";
    const LOGIND_PATH: &str = "/org/freedesktop/login1";
    const LOGIND_MANAGER: &str = "org.freedesktop.login1.Manager";

    let connection = Connection::system().context("no D-Bus system bus")?;
    let proxy = Proxy::new(&connection, LOGIND_DESTINATION, LOGIND_PATH, LOGIND_MANAGER)?;
    proxy
        .call::<_, _, ()>(method, &(true,))
        .with_context(|| format!("logind refused {method}"))
}

/// Apps cannot suspend or power off an Android phone.
#[cfg(target_os = "android")]
fn call_logind(method: &str) -> anyhow::Result<()> {
    anyhow::bail!("{method} is not available on Android")
}
