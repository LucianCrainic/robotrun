//! Monitor mode's view state: when each test of the active run finished, so
//! the monitor can draw the run's pace and its latest results. The session
//! keeps statuses, not times; this is what the TUI saw arrive.
use robotrun_core::execution::results::Status;
use std::{collections::HashMap, time::Instant};

/// A test of the active run that finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finish {
    pub id: String,
    pub status: Status,
    /// When the TUI learnt of it (the time its status arrived).
    pub at: Instant,
}

#[derive(Clone, Debug, Default)]
pub struct MonitorView {
    /// Oldest first.
    pub finishes: Vec<Finish>,
    /// Test id to its entry in `finishes`.
    index: HashMap<String, usize>,
    /// A run is being recorded: from `RunStarted` to its `RunEnded`.
    recording: bool,
}

impl MonitorView {
    /// A run started: forget the previous one's finishes.
    pub fn start(&mut self) {
        self.finishes.clear();
        self.index.clear();
        self.recording = true;
    }
    /// The run ended; its final statuses (from output.xml) arrive before this.
    pub fn end(&mut self) {
        self.recording = false;
    }
    /// A status arrived for `id` at `at`. A second status for the same test
    /// (output.xml settling what the console reported) keeps the first time.
    pub fn record(&mut self, id: &str, status: Status, at: Instant) {
        if !self.recording {
            return;
        }
        if let Some(&at) = self.index.get(id) {
            self.finishes[at].status = status;
            return;
        }
        self.index.insert(id.to_owned(), self.finishes.len());
        self.finishes.push(Finish {
            id: id.to_owned(),
            status,
            at,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn finishes_are_recorded_once_per_test_and_only_during_a_run() {
        let mut monitor = MonitorView::default();
        let start = Instant::now();
        monitor.record("a", Status::Pass, start);
        assert!(monitor.finishes.is_empty(), "no run, nothing recorded");
        monitor.start();
        monitor.record("a", Status::Pass, start);
        monitor.record("b", Status::Fail, start + Duration::from_secs(1));
        // output.xml settles `a`: its status changes, its time stays.
        monitor.record("a", Status::Fail, start + Duration::from_secs(2));
        assert_eq!(monitor.finishes.len(), 2);
        assert_eq!(monitor.finishes[0].status, Status::Fail);
        assert_eq!(monitor.finishes[0].at, start);
        monitor.end();
        monitor.record("c", Status::Pass, start);
        assert_eq!(monitor.finishes.len(), 2);
        monitor.start();
        assert!(monitor.finishes.is_empty());
    }
}
