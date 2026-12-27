//! The heavy-job slots: at most `max` videos being processed at once on the machine, across all users. A worker asks for a slot
//! before a heavy job (`POST /internal/slot`) and gives it back when the job ends (`POST /internal/slot/release`).
//!
//! Waiting is first come, first served. The answer is a long poll: the request is held until the slot is granted or the poll time
//! is up (then `granted:false` with the place in the line), and the worker asks again. A waiting job that stops asking is dropped
//! from the line; a slot that was granted and never picked up is taken back; the slots of a worker that is gone are freed.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::sync::Notify;

/// A waiting job that has not asked for this long has given up.
const STALE_WAITING: Duration = Duration::from_secs(10);
/// A slot granted in an answer that never arrived is taken back after this long.
const STALE_GRANTED: Duration = Duration::from_secs(15);

/// The job of one user (job ids are the worker's own, so they only mean something with the user).
pub type Key = (i64, String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Granted,
    /// Not yet; the place in the line (1 is next).
    Waiting(usize),
}

struct Held {
    granted_at: Instant,
    collected: bool,
}

#[derive(Default)]
struct State {
    held: HashMap<Key, Held>,
    queue: Vec<(Key, Instant)>,
}

pub struct Slots {
    max: usize,
    state: Mutex<State>,
    changed: Notify,
}

impl Slots {
    pub fn new(max: usize) -> Self {
        Self { max: max.max(1), state: Mutex::new(State::default()), changed: Notify::new() }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// One look: grants the slot when there is room and this job is first, else says the place in the line.
    pub fn try_acquire(&self, key: &Key, now: Instant) -> Answer {
        let mut state = self.state();
        Self::forget_stale(&mut state, now);
        if let Some(held) = state.held.get_mut(key) {
            held.collected = true;
            return Answer::Granted;
        }
        match state.queue.iter_mut().find(|(waiting, _)| waiting == key) {
            Some(entry) => entry.1 = now,
            None => state.queue.push((key.clone(), now)),
        }
        while state.held.len() < self.max && !state.queue.is_empty() {
            let (first, _) = state.queue.remove(0);
            state.held.insert(first, Held { granted_at: now, collected: false });
        }
        if let Some(held) = state.held.get_mut(key) {
            held.collected = true;
            return Answer::Granted;
        }
        let place = state.queue.iter().position(|(waiting, _)| waiting == key).map_or(1, |at| at + 1);
        Answer::Waiting(place)
    }

    fn forget_stale(state: &mut State, now: Instant) {
        state.queue.retain(|(_, asked)| now.duration_since(*asked) < STALE_WAITING);
        state.held.retain(|_, held| held.collected || now.duration_since(held.granted_at) < STALE_GRANTED);
    }

    /// Asks until granted or `wait` is up. Wakes when a slot is given back.
    pub async fn acquire(&self, key: &Key, wait: Duration) -> Answer {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            // Listen before looking, so that a release between the two is not missed.
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let answer = self.try_acquire(key, Instant::now());
            if answer == Answer::Granted || tokio::time::Instant::now() >= deadline {
                return answer;
            }
            let next_look = (tokio::time::Instant::now() + Duration::from_secs(1)).min(deadline);
            let _ = tokio::time::timeout_at(next_look, notified).await;
        }
    }

    /// Gives a slot back, or leaves the line. True when the job had either.
    pub fn release(&self, key: &Key) -> bool {
        let mut state = self.state();
        let had = state.held.remove(key).is_some() | { let before = state.queue.len(); state.queue.retain(|(waiting, _)| waiting != key); state.queue.len() != before };
        drop(state);
        self.changed.notify_waiters();
        had
    }

    /// A worker is gone: its slots and its places in the line are free.
    pub fn free_user(&self, user_id: i64) {
        let mut state = self.state();
        state.held.retain(|(user, _), _| *user != user_id);
        state.queue.retain(|((user, _), _)| *user != user_id);
        drop(state);
        self.changed.notify_waiters();
    }

    /// How many slots this user's jobs hold (a worker with a running heavy job is not idle).
    pub fn held_by(&self, user_id: i64) -> usize {
        self.state().held.keys().filter(|(user, _)| *user == user_id).count()
    }

    /// Takes back what went stale; the gateway calls this every second.
    pub fn sweep(&self) {
        Self::forget_stale(&mut self.state(), Instant::now());
        self.changed.notify_waiters();
    }

    pub fn held_count(&self) -> usize {
        self.state().held.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(user: i64, job: &str) -> Key {
        (user, job.to_string())
    }

    #[test]
    fn two_slots_then_a_line_in_order() {
        let slots = Slots::new(2);
        let now = Instant::now();
        assert_eq!(slots.try_acquire(&key(1, "a"), now), Answer::Granted);
        assert_eq!(slots.try_acquire(&key(2, "b"), now), Answer::Granted);
        assert_eq!(slots.try_acquire(&key(3, "c"), now), Answer::Waiting(1));
        assert_eq!(slots.try_acquire(&key(4, "d"), now), Answer::Waiting(2));
        // Asking again does not lose the place or take another.
        assert_eq!(slots.try_acquire(&key(4, "d"), now), Answer::Waiting(2));
        assert_eq!(slots.try_acquire(&key(1, "a"), now), Answer::Granted);
        assert_eq!(slots.held_count(), 2);
        assert!(slots.release(&key(1, "a")));
        assert_eq!(slots.try_acquire(&key(4, "d"), now), Answer::Waiting(1), "the freed slot is c's, d is first in line");
        assert_eq!(slots.try_acquire(&key(3, "c"), now), Answer::Granted);
        assert_eq!(slots.try_acquire(&key(4, "d"), now), Answer::Waiting(1));
        assert!(!slots.release(&key(9, "never")));
    }

    #[test]
    fn a_dead_workers_slots_and_places_are_freed() {
        let slots = Slots::new(1);
        let now = Instant::now();
        assert_eq!(slots.try_acquire(&key(1, "a"), now), Answer::Granted);
        assert_eq!(slots.try_acquire(&key(1, "b"), now), Answer::Waiting(1));
        assert_eq!(slots.try_acquire(&key(2, "c"), now), Answer::Waiting(2));
        assert_eq!(slots.held_by(1), 1);
        slots.free_user(1);
        assert_eq!(slots.held_by(1), 0);
        assert_eq!(slots.try_acquire(&key(2, "c"), now), Answer::Granted);
    }

    #[test]
    fn jobs_that_stop_asking_are_dropped() {
        let slots = Slots::new(1);
        let start = Instant::now();
        assert_eq!(slots.try_acquire(&key(1, "a"), start), Answer::Granted);
        assert_eq!(slots.try_acquire(&key(2, "b"), start), Answer::Waiting(1));
        // b goes quiet; c asks later and is first in line, not second.
        let later = start + Duration::from_secs(11);
        assert_eq!(slots.try_acquire(&key(3, "c"), later), Answer::Waiting(1));
        // a was collected, so it keeps the slot however long the job runs.
        assert_eq!(slots.held_count(), 1);
    }

    #[test]
    fn a_slot_nobody_collected_is_taken_back() {
        let slots = Slots::new(1);
        let start = Instant::now();
        // Two waiting, one slot: the first is granted by the second's ask and is not collected.
        assert_eq!(slots.try_acquire(&key(6, "f"), start), Answer::Granted);
        assert_eq!(slots.try_acquire(&key(7, "g"), start), Answer::Waiting(1));
        slots.release(&key(6, "f"));
        assert_eq!(slots.try_acquire(&key(8, "h"), start), Answer::Waiting(1), "g is first and now holds the slot, uncollected");
        assert_eq!(slots.try_acquire(&key(8, "h"), start + Duration::from_secs(16)), Answer::Granted, "g never came: its slot went to the next");
    }

    #[tokio::test]
    async fn a_long_poll_wakes_when_a_slot_is_released() {
        let slots = std::sync::Arc::new(Slots::new(1));
        assert_eq!(slots.acquire(&key(1, "a"), Duration::from_secs(1)).await, Answer::Granted);
        let waiter = { let slots = slots.clone(); tokio::spawn(async move { slots.acquire(&key(2, "b"), Duration::from_secs(5)).await }) };
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiter.is_finished());
        slots.release(&key(1, "a"));
        assert_eq!(tokio::time::timeout(Duration::from_secs(2), waiter).await.unwrap().unwrap(), Answer::Granted);
        assert_eq!(slots.acquire(&key(3, "c"), Duration::from_millis(50)).await, Answer::Waiting(1));
    }
}
