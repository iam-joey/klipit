//! One way to run the same work over a list on several threads: each thread takes the next item that nobody has taken, and the results come back in the
//! order of the items, whichever thread finished first. A panic in the work is a panic of the caller.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// `work` of every one of `items`, on up to `workers` threads (one at least), in the order of the items.
pub fn map_parallel<T: Sync, R: Send>(
    items: &[T],
    workers: usize,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    map_parallel_with(items, workers, || (), |(), item| work(item))
}

/// The same, where each thread has a state of its own, made by `init` when the thread starts (and not at all when there is nothing to do) and handed to
/// `work` with each item that thread takes.
pub fn map_parallel_with<T: Sync, R: Send, S>(
    items: &[T],
    workers: usize,
    init: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, &T) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let mut made: Vec<(usize, R)> = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers.max(1).min(items.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut state = init();
                    let mut mine = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(at) else {
                            break mine;
                        };
                        mine.push((at, work(&mut state, item)));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    made.sort_by_key(|(at, _)| *at);
    made.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    #[test]
    fn the_results_are_in_the_order_of_the_items_whoever_finishes_first() {
        let items: Vec<u64> = (0..40).collect();
        // The early items take the longest, so they finish last.
        let squares = map_parallel(&items, 4, |n| {
            std::thread::sleep(Duration::from_millis(40 - n));
            n * n
        });
        assert_eq!(squares, items.iter().map(|n| n * n).collect::<Vec<_>>());
    }

    #[test]
    fn no_items_start_no_thread_and_no_state() {
        let started = AtomicUsize::new(0);
        let none: Vec<u8> = map_parallel_with(
            &[] as &[u8],
            4,
            || started.fetch_add(1, Ordering::SeqCst),
            |_, _| 0,
        );
        assert!(none.is_empty());
        assert_eq!(started.load(Ordering::SeqCst), 0);
        // No threads asked for is one.
        assert_eq!(map_parallel(&[1, 2, 3], 0, |n| *n), [1, 2, 3]);
    }

    #[test]
    fn each_thread_has_one_state_of_its_own_and_there_are_no_more_threads_than_items() {
        let started = AtomicUsize::new(0);
        let items: Vec<usize> = (0..3).collect();
        let counted = map_parallel_with(
            &items,
            8,
            || started.fetch_add(1, Ordering::SeqCst),
            |_, n| *n,
        );
        assert_eq!(counted, items);
        assert!(started.load(Ordering::SeqCst) <= 3);
        // The state is kept from one item to the next of the same thread: the first item each thread takes finds it new.
        let made = AtomicUsize::new(0);
        let new_state = || {
            made.fetch_add(1, Ordering::SeqCst);
            0usize
        };
        let tally = map_parallel_with(&[(); 20], 2, new_state, |taken, ()| {
            *taken += 1;
            *taken
        });
        assert_eq!(tally.len(), 20);
        // (A thread that found the list taken already has a state and no item, so at most as many firsts as states.)
        let firsts = tally.iter().filter(|&&n| n == 1).count();
        assert!(
            (1..=made.load(Ordering::SeqCst)).contains(&firsts) && made.load(Ordering::SeqCst) <= 2,
            "{firsts} firsts, {} states",
            made.load(Ordering::SeqCst)
        );
    }

    #[test]
    #[should_panic(expected = "the work went wrong")]
    fn a_panic_in_the_work_is_the_callers() {
        map_parallel(&[1, 2, 3], 2, |_| -> u8 { panic!("the work went wrong") });
    }
}
