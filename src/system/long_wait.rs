//! Waits that last minutes, off gpui's background threads.
//!
//! gpui's background executor has one thread per core, and every page's
//! reads, scans and polls share them. A wait for Omarchy's terminal to
//! close (up to fifteen minutes) or for a value a terminal sets held one of
//! those threads for all that time; a few terminal actions in a row slowed
//! everything else in the window. These run on a thread of their own and
//! the task awaits the answer.
use std::future::Future;

/// Runs `wait` on a thread of its own; the future resolves to what it
/// returned, or `None` if the thread could not start or panicked.
pub fn on_own_thread<T, F>(name: &str, wait: F) -> impl Future<Output = Option<T>> + use<T, F>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tx, rx) = smol::channel::bounded(1);
    let started = std::thread::Builder::new()
        .name(name.to_string())
        .spawn(move || {
            let _ = tx.send_blocking(wait());
        });
    if let Err(e) = started {
        log::error!("Could not start a thread to wait on: {e}");
    }
    async move { rx.recv().await.ok() }
}

#[cfg(test)]
mod tests {
    use super::on_own_thread;

    #[test]
    fn the_answer_comes_back() {
        let answer = smol::block_on(on_own_thread("test-wait", || 6 * 7));
        assert_eq!(answer, Some(42));
        let lost = smol::block_on(on_own_thread("test-panic", || -> u8 { panic!("gone") }));
        assert_eq!(lost, None);
    }
}
