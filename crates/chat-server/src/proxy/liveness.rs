//! A proxy's half of the global liveness ping: judging its own clients.
//!
//! The chat worker raises the round and sends `ping{round}` to the lobby
//! channel; every session of every proxy receives it, forwards it to its client
//! and asks [`Watch`] what to do. The proxy has no timer of its own.

use std::collections::VecDeque;

/// What a session does with a ping of a round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    /// Forward `ping{round}` to the client.
    Ping(u64),
    /// The client left `misses` pings in a row unanswered.
    Evict,
    /// Not a newer round.
    Nothing,
}

/// One client's liveness, counted in pings actually forwarded (a session that
/// saw rounds 5 and 9 forwarded two pings, not five).
///
/// | state | key | bound | cleared by |
/// | --- | --- | --- | --- |
/// | `outstanding` | forwarded rounds not answered yet, oldest first | `misses` (evicted before one more is added) | a `pong` of that round or a later one |
/// | `sent` | the last round forwarded, `None` before the first | — | — |
///
/// Lives as long as its session.
#[derive(Clone, Debug)]
pub struct Watch {
    misses: usize,
    sent: Option<u64>,
    outstanding: VecDeque<u64>,
}

impl Watch {
    pub fn new(misses: u32) -> Watch {
        let misses = usize::try_from(misses.max(1)).unwrap_or(usize::MAX);
        Watch { misses, sent: None, outstanding: VecDeque::with_capacity(misses.min(64)) }
    }

    pub fn tick(&mut self, round: u64) -> Tick {
        if self.sent.is_some_and(|sent| round <= sent) {
            return Tick::Nothing;
        }
        if self.outstanding.len() >= self.misses {
            return Tick::Evict;
        }
        self.sent = Some(round);
        self.outstanding.push_back(round);
        Tick::Ping(round)
    }

    /// A `pong{round}`: that round and every earlier one are answered. A round
    /// never forwarded changes nothing.
    pub fn pong(&mut self, round: u64) {
        if self.sent.is_none_or(|sent| round > sent) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_client_is_evicted_at_the_round_after_its_last_allowed_miss() {
        let mut w = Watch::new(2);
        assert_eq!(w.tick(6), Tick::Ping(6));
        assert_eq!(w.tick(7), Tick::Ping(7));
        assert_eq!(w.tick(8), Tick::Evict);
    }

    #[test]
    fn answering_keeps_a_client_forever() {
        let mut w = Watch::new(1);
        for round in 1..100 {
            assert_eq!(w.tick(round), Tick::Ping(round));
            w.pong(round);
        }
        assert_eq!(w.unanswered(), 0);
    }

    #[test]
    fn a_late_answer_to_an_older_round_still_counts_for_that_round() {
        let mut w = Watch::new(2);
        w.tick(1);
        w.tick(2);
        w.pong(1);
        assert_eq!(w.unanswered(), 1);
        assert_eq!(w.tick(3), Tick::Ping(3));
    }

    #[test]
    fn answers_to_rounds_never_sent_or_older_ones_change_nothing() {
        let mut w = Watch::new(2);
        w.pong(11);
        assert_eq!(w.unanswered(), 0);
        w.tick(11);
        w.pong(12);
        assert_eq!(w.unanswered(), 1, "round 12 was never forwarded");
        w.pong(11);
        w.pong(10);
        assert_eq!(w.unanswered(), 0);
        assert_eq!(w.tick(11), Tick::Nothing, "the same round twice");
    }

    #[test]
    fn skipped_rounds_count_as_one_ping() {
        let mut w = Watch::new(2);
        assert_eq!(w.tick(5), Tick::Ping(5));
        assert_eq!(w.tick(9), Tick::Ping(9));
        assert_eq!(w.tick(12), Tick::Evict);
    }
}
