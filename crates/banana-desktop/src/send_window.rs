//! A small sliding-window send limiter that other senders can reuse.
//!
//! It remembers when recent sends went out and says when the next one may go, allowing at most `max` sends in any
//! `window`. It knows nothing about what is sent.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// At most `max` sends in any `window`.
#[derive(Clone, Debug)]
pub(crate) struct SendWindow {
    max: usize,
    window: Duration,
    sent: VecDeque<Instant>,
}

impl SendWindow {
    pub(crate) fn new(max: usize, window: Duration) -> Self {
        Self {
            max: max.max(1),
            window,
            sent: VecDeque::new(),
        }
    }

    /// Forgets sends that are now a full window old.
    fn prune(&mut self, now: Instant) {
        while self
            .sent
            .front()
            .is_some_and(|oldest| now.saturating_duration_since(*oldest) >= self.window)
        {
            self.sent.pop_front();
        }
    }

    /// When the next send may go out: `now` when there is room, otherwise the moment the oldest send leaves the window.
    pub(crate) fn ready_at(&mut self, now: Instant) -> Instant {
        self.prune(now);
        if self.sent.len() < self.max {
            return now;
        }
        self.sent
            .front()
            .map_or(now, |oldest| (*oldest + self.window).max(now))
    }

    /// Records one send at `now`. Call only when `ready_at(now) <= now`.
    pub(crate) fn record(&mut self, now: Instant) {
        self.prune(now);
        if self.sent.len() >= self.max {
            self.sent.pop_front();
        }
        self.sent.push_back(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_sends_fit_and_the_sixth_waits_for_the_window() {
        let start = Instant::now();
        let mut window = SendWindow::new(5, Duration::from_secs(20));
        for _ in 0..5 {
            assert!(window.ready_at(start) <= start);
            window.record(start);
        }
        assert_eq!(window.ready_at(start), start + Duration::from_secs(20));
        let later = start + Duration::from_secs(12);
        assert_eq!(window.ready_at(later), start + Duration::from_secs(20));
        let open = start + Duration::from_secs(20);
        assert!(window.ready_at(open) <= open);
    }

    #[test]
    fn each_send_leaves_the_window_on_its_own_schedule() {
        let t0 = Instant::now();
        let mut window = SendWindow::new(5, Duration::from_millis(200));
        for i in 0..5 {
            let at = t0 + Duration::from_millis(i * 10);
            assert!(window.ready_at(at) <= at);
            window.record(at);
        }
        let at = t0 + Duration::from_millis(200);
        assert!(window.ready_at(at) <= at);
        window.record(at);
        assert_eq!(
            window.ready_at(t0 + Duration::from_millis(205)),
            t0 + Duration::from_millis(210)
        );
        window.record(t0 + Duration::from_millis(210));
        assert_eq!(
            window.ready_at(t0 + Duration::from_millis(215)),
            t0 + Duration::from_millis(220)
        );
    }
}
