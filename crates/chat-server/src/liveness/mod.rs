//! The global liveness ping.
//!
//! One ticker for the whole server raises a round number every
//! `interval_ms` ([`ticker`]); every session sees the new round, sends
//! `ping{round}` and judges its own client with [`Watch`]. The ticker is the
//! requirement itself ("a client that does not answer the global liveness ping
//! leaves"), not a polling loop: nothing else in the server waits on a clock
//! except the `hello` deadline.

use std::collections::VecDeque;
use std::time::Duration;
use tokio::sync::watch;

/// What a session does at a new round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    /// Send `ping{round}`.
    Ping(u64),
    /// The client left `misses` pings in a row unanswered.
    Evict,
    /// Not a newer round.
    Nothing,
}

/// One client's liveness, counted in pings actually sent (a session that saw
/// rounds 5 and 9 sent two pings, not five).
///
/// | state | key | bound | cleared by |
/// | --- | --- | --- | --- |
/// | `outstanding` | pinged rounds not answered yet, oldest first | `misses` (evicted before one more is added) | a `pong` of that round or a later one |
/// | `sent` | the last round pinged (the round at connection before the first ping) | — | — |
///
/// Lives as long as its session.
#[derive(Clone, Debug)]
pub struct Watch {
    misses: usize,
    sent: u64,
    outstanding: VecDeque<u64>,
}

impl Watch {
    pub fn new(misses: u32, current_round: u64) -> Watch {
        let misses = usize::try_from(misses.max(1)).unwrap_or(usize::MAX);
        Watch { misses, sent: current_round, outstanding: VecDeque::with_capacity(misses.min(64)) }
    }

    pub fn tick(&mut self, round: u64) -> Tick {
        if round <= self.sent {
            return Tick::Nothing;
        }
        if self.outstanding.len() >= self.misses {
            return Tick::Evict;
        }
        self.sent = round;
        self.outstanding.push_back(round);
        Tick::Ping(round)
    }

    /// A `pong{round}`: that round and every earlier one are answered. A round
    /// never pinged changes nothing.
    pub fn pong(&mut self, round: u64) {
        if round > self.sent {
            return;
        }
        while self.outstanding.front().is_some_and(|r| *r <= round) {
            self.outstanding.pop_front();
        }
    }

    pub fn unanswered(&self) -> usize {
        self.outstanding.len()
    }
}

/// Starts the global round ticker. The first round is raised one interval after start.
pub fn ticker(interval: Duration) -> (watch::Receiver<u64>, tokio::task::JoinHandle<()>) {
    let (tx, rx) = watch::channel(0u64);
    let task = tokio::spawn(async move {
        let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            timer.tick().await;
            tx.send_modify(|round| *round += 1);
            if tx.is_closed() {
                return;
            }
        }
    });
    (rx, task)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_client_is_evicted_at_the_round_after_its_last_allowed_miss() {
        let mut w = Watch::new(2, 5);
        assert_eq!(w.tick(6), Tick::Ping(6));
        assert_eq!(w.tick(7), Tick::Ping(7));
        assert_eq!(w.tick(8), Tick::Evict);
    }

    #[test]
    fn answering_keeps_a_client_forever() {
        let mut w = Watch::new(1, 0);
        for round in 1..100 {
            assert_eq!(w.tick(round), Tick::Ping(round));
            w.pong(round);
        }
        assert_eq!(w.unanswered(), 0);
    }

    #[test]
    fn a_late_answer_to_an_older_round_still_counts_for_that_round() {
        let mut w = Watch::new(2, 0);
        w.tick(1);
        w.tick(2);
        w.pong(1);
        assert_eq!(w.unanswered(), 1);
        assert_eq!(w.tick(3), Tick::Ping(3));
    }

    #[test]
    fn answers_to_rounds_never_sent_or_older_ones_change_nothing() {
        let mut w = Watch::new(2, 10);
        w.pong(11);
        assert_eq!(w.unanswered(), 0);
        w.tick(11);
        w.pong(11);
        w.pong(10);
        assert_eq!(w.unanswered(), 0);
        assert_eq!(w.tick(11), Tick::Nothing, "the same round twice");
    }

    #[test]
    fn skipped_rounds_count_as_one_ping() {
        // A session that missed ticker updates sees only the latest round.
        let mut w = Watch::new(2, 0);
        assert_eq!(w.tick(5), Tick::Ping(5));
        assert_eq!(w.tick(9), Tick::Ping(9));
        assert_eq!(w.tick(12), Tick::Evict);
    }

    #[tokio::test(start_paused = true)]
    async fn the_ticker_raises_one_round_per_interval() {
        let (mut rx, _task) = ticker(Duration::from_millis(100));
        assert_eq!(*rx.borrow(), 0);
        rx.changed().await.unwrap();
        assert_eq!(*rx.borrow_and_update(), 1);
        rx.changed().await.unwrap();
        assert_eq!(*rx.borrow_and_update(), 2);
    }
}
