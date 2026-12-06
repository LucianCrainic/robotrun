//! The TUI's panic hook gives the terminal back only when the UI thread
//! panics. The engine survives a job's panic on a worker thread; restoring
//! the terminal then would leave a running TUI drawing on a cooked terminal.
//! (Its own test binary: the panic hook is process-wide.)
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[test]
fn only_a_panic_on_the_ui_thread_restores_the_terminal() {
    let restored = Arc::new(AtomicUsize::new(0));
    let count = restored.clone();
    robotrun::ui::restore_on_panic(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    // A worker thread (an engine job) panics: the terminal stays the TUI's.
    let worker = std::thread::spawn(|| panic!("a job panicked"));
    assert!(worker.join().is_err());
    assert_eq!(restored.load(Ordering::SeqCst), 0);
    // The UI thread panics: the terminal is given back.
    let ui = std::panic::catch_unwind(|| panic!("the UI panicked"));
    assert!(ui.is_err());
    assert_eq!(restored.load(Ordering::SeqCst), 1);
    let _ = std::panic::take_hook();
}
