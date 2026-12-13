//! Self-heal state machine for the "every candidate was occupied" case (V-F6).
//!
//! v1.2 V-F6 fixed the *first* half of the hotkey story: the candidates are
//! tried with a real `RegisterHotKey`, a successful one becomes effective and
//! the persisted setting is rewritten to it. What it did not cover is the
//! steady state: when **all** candidates were occupied the app had no usable
//! summon shortcut until the next restart, even after the program that held the
//! keys exited.
//!
//! This state machine is the second half. It is deliberately platform-neutral
//! and free of Win32/registry details so the "all failed -> later one succeeds
//! -> effective becomes usable" transition can be unit tested with an injected
//! registration function (see the tests at the bottom).
//!
//! The owning platform code decides *when* `retry_round` runs (on Windows: a
//! `SetTimer` on the listener thread, see `platform/windows/clipboard.rs`) and
//! what "registering" means (a real `RegisterHotKey` there).

/// Retry cadence while nothing is registered.
///
/// Kept at ~2s so the observable gap between "the occupying program exits" and
/// "the shortcut works again" stays inside the 3-5s acceptance window: one
/// `SetTimer` tick plus the registration attempt is all the latency there is.
pub const HOTKEY_RETRY_INTERVAL_MS: u64 = 2_000;

/// Tracks one "all candidates are occupied" episode until it heals.
#[derive(Debug, Clone)]
pub struct HotkeyRecovery {
    candidates: Vec<String>,
    effective: Option<String>,
    rounds: u32,
}

impl HotkeyRecovery {
    /// `candidates` must be the same ordered table the startup attempt used.
    pub fn new(candidates: Vec<String>) -> Self {
        Self {
            candidates,
            effective: None,
            rounds: 0,
        }
    }

    /// The candidates this episode retries, in order.
    pub fn candidates(&self) -> &[String] {
        &self.candidates
    }

    /// Number of retry rounds performed so far (0 before the first tick).
    pub fn rounds(&self) -> u32 {
        self.rounds
    }

    /// The shortcut this episode recovered, `None` while nothing works.
    pub fn effective(&self) -> Option<&str> {
        self.effective.as_deref()
    }

    /// Whether the episode is over (a candidate really registered).
    pub fn is_recovered(&self) -> bool {
        self.effective.is_some()
    }

    /// One retry round: walk the candidate table in order and return the first
    /// shortcut that `register` accepts.
    ///
    /// `register` must perform a *real* registration attempt: this function
    /// trusts its verdict, so a shortcut only becomes effective after it
    /// returned `true` — exactly the V-F6 rule "never publish an unregistered
    /// combination". Returns `None` when every candidate is still occupied;
    /// once a round succeeded, further rounds are no-ops (idempotent).
    pub fn retry_round(&mut self, register: &mut dyn FnMut(&str) -> bool) -> Option<String> {
        if self.effective.is_some() {
            return None;
        }
        self.rounds += 1;
        for candidate in &self.candidates {
            if register(candidate) {
                self.effective = Some(candidate.clone());
                return self.effective.clone();
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Vec<String> {
        vec![
            "Ctrl+Shift+V".to_string(),
            "Ctrl+Alt+V".to_string(),
            "Alt+Shift+V".to_string(),
        ]
    }

    #[test]
    fn all_candidates_failing_then_one_freeing_up_heals_the_effective_shortcut() {
        use std::cell::Cell;

        let mut recovery = HotkeyRecovery::new(table());

        // Before anything ran: nothing is registered, so nothing may be claimed.
        assert_eq!(recovery.effective(), None);
        assert!(!recovery.is_recovered());
        assert_eq!(recovery.rounds(), 0);

        // Injected failure budget: the occupying program holds all three
        // candidates for the first two rounds (6 registration attempts).
        let attempts = Cell::new(0usize);
        let mut occupied = |_: &str| {
            attempts.set(attempts.get() + 1);
            attempts.get() > 6
        };

        // Rounds 1+2: every candidate is really tried, still nothing usable.
        assert_eq!(recovery.retry_round(&mut occupied), None);
        assert_eq!(recovery.effective(), None);
        assert!(!recovery.is_recovered());
        assert_eq!(attempts.get(), 3, "one round must try all three candidates");
        assert_eq!(recovery.retry_round(&mut occupied), None);
        assert_eq!(recovery.effective(), None);
        assert_eq!(recovery.rounds(), 2);

        // Round 3: the first candidate became free -> it is adopted verbatim.
        assert_eq!(
            recovery.retry_round(&mut occupied),
            Some("Ctrl+Shift+V".to_string())
        );
        assert_eq!(recovery.effective(), Some("Ctrl+Shift+V"));
        assert!(recovery.is_recovered());
        assert_eq!(recovery.rounds(), 3);

        // Healed episodes stop retrying: no further registration attempts.
        let before = attempts.get();
        assert_eq!(recovery.retry_round(&mut occupied), None);
        assert_eq!(
            attempts.get(),
            before,
            "a healed episode must not keep retrying"
        );
        assert_eq!(recovery.effective(), Some("Ctrl+Shift+V"));
    }

    #[test]
    fn a_later_candidate_wins_when_the_default_stays_occupied() {
        use std::cell::RefCell;

        let mut recovery = HotkeyRecovery::new(table());
        let seen = RefCell::new(Vec::new());
        let mut register = |candidate: &str| {
            seen.borrow_mut().push(candidate.to_string());
            candidate == "Alt+Shift+V"
        };

        assert_eq!(
            recovery.retry_round(&mut register),
            Some("Alt+Shift+V".to_string())
        );
        assert_eq!(
            *seen.borrow(),
            table(),
            "the candidate order must be preserved"
        );
        assert_eq!(recovery.effective(), Some("Alt+Shift+V"));
    }

    #[test]
    fn a_retry_episode_writes_the_settings_at_most_once() {
        use std::cell::Cell;

        // Sequence assertion for "one write per startup": the occupying program
        // holds every candidate for three 2s ticks, then frees them. `writes`
        // records every tick on which the app layer would persist (it may only do
        // that on the round that really registered, lib.rs "adopt it here").
        let mut recovery = HotkeyRecovery::new(table());
        let attempts = Cell::new(0usize);
        let mut writes: Vec<usize> = Vec::new();

        for tick in 0..10 {
            let mut register = |_: &str| {
                attempts.set(attempts.get() + 1);
                // 3 candidates x 3 failed rounds = 9 occupied attempts, then free.
                attempts.get() > 9
            };
            if recovery.retry_round(&mut register).is_some() {
                writes.push(tick);
            }
        }

        assert_eq!(
            writes,
            vec![3],
            "the settings may be written on exactly one 2s tick, the one that registered"
        );
        assert_eq!(
            attempts.get(),
            10,
            "3 failed rounds x 3 candidates + 1 successful attempt"
        );
        assert_eq!(recovery.effective(), Some("Ctrl+Shift+V"));
        assert!(recovery.is_recovered());
    }

    #[test]
    fn retry_cadence_stays_inside_the_three_to_five_second_window() {
        // One full interval plus the registration attempt is the worst case gap
        // between the occupying program exiting and the shortcut working again.
        // The acceptance window is 3-5s: a 4-5s cadence would risk crossing the
        // 5s ceiling on a slow tick, so the cadence stays at ~2s.
        assert_eq!(HOTKEY_RETRY_INTERVAL_MS, 2_000);
        assert!(
            HOTKEY_RETRY_INTERVAL_MS + 1_000 <= 5_000,
            "worst case recovery gap must stay under the 5s ceiling"
        );
        assert!(
            HOTKEY_RETRY_INTERVAL_MS < 4_000,
            "a 4-5s cadence would make the recovery gap overshoot"
        );
    }
}
