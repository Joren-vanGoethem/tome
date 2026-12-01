//! Keeps the machine awake while an audiobook plays, through a logind
//! inhibitor lock (works on Hyprland and any systemd/elogind session).

use anyhow::Context;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedFd;

const LOGIND_DESTINATION: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const LOGIND_MANAGER: &str = "org.freedesktop.login1.Manager";

/// Holds a logind `sleep` inhibitor lock while active.
///
/// Failures (no system bus, no logind, denied by polkit) are logged and
/// otherwise ignored; a new attempt is made on the next activation.
#[derive(Default)]
pub struct SleepInhibitor {
    connection: Option<Connection>,
    /// Releasing the lock is closing this fd.
    lock: Option<OwnedFd>,
    active: bool,
}

impl SleepInhibitor {
    /// Creates an inactive inhibitor; the system bus is connected lazily.
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes or releases the lock. Cheap and idempotent: only transitions
    /// touch D-Bus, so it may be called every frame.
    pub fn set_active(&mut self, active: bool) {
        if active == self.active {
            return;
        }
        self.active = active;
        if !active {
            self.lock = None;
            return;
        }
        match self.acquire() {
            Ok(fd) => self.lock = Some(fd),
            Err(error) => log::warn!("cannot inhibit sleep: {error:#}"),
        }
    }

    /// Whether a lock is currently held.
    #[cfg(test)]
    pub fn is_held(&self) -> bool {
        self.lock.is_some()
    }

    fn acquire(&mut self) -> anyhow::Result<OwnedFd> {
        let connection = self.connection()?;
        let proxy = Proxy::new(connection, LOGIND_DESTINATION, LOGIND_PATH, LOGIND_MANAGER)?;
        let fd = proxy
            .call(
                "Inhibit",
                &("sleep", "Tome", "Playing an audiobook", "block"),
            )
            .context("logind refused the inhibitor lock")?;
        Ok(fd)
    }

    fn connection(&mut self) -> anyhow::Result<&Connection> {
        if self.connection.is_none() {
            let connection = Connection::system().context("no D-Bus system bus")?;
            self.connection = Some(connection);
        }
        self.connection
            .as_ref()
            .context("system bus connection missing")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_without_lock_is_a_no_op() {
        let mut inhibitor = SleepInhibitor::new();
        inhibitor.set_active(false);
        assert!(!inhibitor.is_held());
    }

    #[test]
    #[ignore = "needs a system bus with logind"]
    fn holds_and_releases_lock() {
        let mut inhibitor = SleepInhibitor::new();
        inhibitor.set_active(true);
        inhibitor.set_active(true);
        assert!(inhibitor.is_held());
        inhibitor.set_active(false);
        assert!(!inhibitor.is_held());
    }
}
