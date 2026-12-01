//! Background thread spawning shared by scan, copy and the offline cache.

use std::thread;

use crossbeam_channel::{Receiver, Sender, unbounded};

/// Runs `work` on a named thread and returns its event channel. When the
/// thread cannot start, the channel carries `failed(reason)` instead.
pub fn spawn_worker<E, W, F>(name: &str, failed: F, work: W) -> Receiver<E>
where
    E: Send + 'static,
    W: FnOnce(&Sender<E>) + Send + 'static,
    F: FnOnce(String) -> E,
{
    let (tx, rx) = unbounded();
    let worker_tx = tx.clone();
    let spawned = thread::Builder::new()
        .name(name.to_string())
        .spawn(move || work(&worker_tx));
    if let Err(e) = spawned {
        let _ = tx.send(failed(format!("cannot start {name}: {e}")));
    }
    rx
}
