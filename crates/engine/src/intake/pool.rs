//! Running a few downloads at once.
//!
//! The jobs run on worker threads; everything they report comes back over a channel and is handed to `on_update` on the
//! thread that called [`run`]. So the caller's own state (the progress callback, the manifest it saves) is only ever touched
//! from one thread, with no lock, and does not have to be `Send`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::problem::Problem;

/// How often a set `cancel` is looked for while the workers are busy.
const CANCEL_POLL: Duration = Duration::from_millis(100);
/// How often the caller is given a [`Update::Tick`].
const TICK_EVERY: Duration = Duration::from_millis(500);

/// What a worker reports, as `on_update` gets it.
pub(super) enum Update<P, T> {
    /// Job number `.0` has begun.
    Started(usize),
    /// A little time has passed with nothing said: for a caller that judges how far a job has got by the clock, since some downloads
    /// say nothing until they are done.
    Tick,
    /// Job number `.0` is part of the way through.
    Progress(usize, P),
    /// Job number `.0` finished with this.
    Done(usize, T),
}

enum Message<P, T> {
    Update(Update<P, T>),
    Failed(anyhow::Error),
}

/// Runs jobs `0..count` through `work`, at most `parallel` at a time, each on a worker that takes the next job as it finishes
/// one. `work` gets the job's number, a flag that is set when the whole run is being stopped (it must stop what it is doing
/// soon after), and a way to report progress.
///
/// The first job to fail, or `cancel` being set, stops the run: no new job starts and the flag handed to the running ones is
/// set. That first error is what comes back. A job that still finishes is delivered to `on_update` (its work is not thrown
/// away). An error from `on_update` stops the run the same way.
pub(super) fn run<P: Send, T: Send>(
    count: usize,
    parallel: usize,
    cancel: &AtomicBool,
    work: impl Fn(usize, &AtomicBool, &mut dyn FnMut(P)) -> Result<T> + Sync,
    mut on_update: impl FnMut(Update<P, T>) -> Result<()>,
) -> Result<()> {
    let stop = AtomicBool::new(false);
    let next = AtomicUsize::new(0);
    let (sender, receiver) = mpsc::channel::<Message<P, T>>();
    let mut failure: Option<anyhow::Error> = None;
    thread::scope(|scope| {
        for _ in 0..parallel.clamp(1, count.max(1)) {
            let sender = sender.clone();
            let (work, next, stop) = (&work, &next, &stop);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let job = next.fetch_add(1, Ordering::Relaxed);
                    if job >= count {
                        break;
                    }
                    let _ = sender.send(Message::Update(Update::Started(job)));
                    let mut report = |progress| {
                        let _ = sender.send(Message::Update(Update::Progress(job, progress)));
                    };
                    match work(job, stop, &mut report) {
                        Ok(done) => {
                            let _ = sender.send(Message::Update(Update::Done(job, done)));
                        }
                        Err(error) => {
                            let _ = sender.send(Message::Failed(error));
                            break;
                        }
                    }
                }
            });
        }
        // The loop below ends when every worker has finished and dropped its sender.
        drop(sender);
        let mut ticked = Instant::now();
        loop {
            match receiver.recv_timeout(CANCEL_POLL) {
                Ok(Message::Update(update)) => {
                    let finished = matches!(update, Update::Done(..));
                    // What arrives after the run was stopped is only kept when it is finished work.
                    if failure.is_none() || finished {
                        if let Err(error) = on_update(update) {
                            if failure.is_none() {
                                failure = Some(error);
                                stop.store(true, Ordering::Relaxed);
                            }
                        }
                    }
                }
                Ok(Message::Failed(error)) => {
                    if failure.is_none() {
                        failure = Some(error);
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if failure.is_none() && ticked.elapsed() >= TICK_EVERY {
                ticked = Instant::now();
                if let Err(error) = on_update(Update::Tick) {
                    failure = Some(error);
                    stop.store(true, Ordering::Relaxed);
                }
            }
            if failure.is_none() && cancel.load(Ordering::Relaxed) {
                failure = Some(Problem::cancelled().into());
                stop.store(true, Ordering::Relaxed);
            }
        }
    });
    failure.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::problem::Code;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    /// Sleeps for `total`, a little at a time, and gives up early when told to stop.
    fn busy(total: Duration, stop: &AtomicBool) -> bool {
        let began = Instant::now();
        while began.elapsed() < total {
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
        true
    }

    #[test]
    fn jobs_run_a_few_at_a_time_and_report_to_the_calling_thread() {
        let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        // Not `Send`: it only works if everything is delivered on this thread.
        let seen = Rc::new(RefCell::new(Vec::new()));
        let began = Instant::now();
        run(
            9,
            3,
            &AtomicBool::new(false),
            |job, stop, report: &mut dyn FnMut(u32)| {
                let running = now.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(running, Ordering::SeqCst);
                report(50);
                busy(Duration::from_millis(100), stop);
                now.fetch_sub(1, Ordering::SeqCst);
                Ok(job * 10)
            },
            |update| {
                seen.borrow_mut().push(match update {
                    Update::Progress(job, percent) => (job, percent),
                    Update::Done(job, value) => (job, value as u32 + 1000),
                    Update::Started(_) | Update::Tick => return Ok(()),
                });
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(most.load(Ordering::SeqCst), 3);
        // Nine 100 ms jobs, three at a time: about 300 ms, not 900.
        assert!(began.elapsed() < Duration::from_millis(700));
        let mut seen = seen.take();
        seen.sort_unstable();
        let mut want: Vec<(usize, u32)> = (0..9).map(|job| (job, 50)).collect();
        want.extend((0..9).map(|job| (job, job as u32 * 10 + 1000)));
        want.sort_unstable();
        assert_eq!(seen, want);
    }

    #[test]
    fn one_job_failing_stops_the_rest_and_is_the_error_that_comes_back() {
        let started = AtomicUsize::new(0);
        let stopped_early = AtomicUsize::new(0);
        let error = run(
            20,
            3,
            &AtomicBool::new(false),
            |job, stop, _: &mut dyn FnMut(())| {
                started.fetch_add(1, Ordering::SeqCst);
                if job == 1 {
                    thread::sleep(Duration::from_millis(50));
                    return Err(anyhow::anyhow!("job one broke"));
                }
                if !busy(Duration::from_secs(10), stop) {
                    stopped_early.fetch_add(1, Ordering::SeqCst);
                    return Err(Problem::cancelled().into());
                }
                Ok(())
            },
            |_: Update<(), ()>| Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "job one broke");
        assert_eq!(started.load(Ordering::SeqCst), 3, "no fourth job started");
        assert_eq!(
            stopped_early.load(Ordering::SeqCst),
            2,
            "the others were told to stop"
        );
    }

    #[test]
    fn cancelling_stops_every_running_job_and_says_so() {
        let cancel = AtomicBool::new(false);
        let began = Instant::now();
        let error = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(150));
                cancel.store(true, Ordering::Relaxed);
            });
            run(
                10,
                3,
                &cancel,
                |_, stop, _: &mut dyn FnMut(())| {
                    busy(Duration::from_secs(30), stop);
                    Err::<(), _>(Problem::cancelled().into())
                },
                |_: Update<(), ()>| Ok(()),
            )
        })
        .unwrap_err();
        assert!(Problem::is_cancelled(&error), "{error:#}");
        assert_eq!(Problem::of(&error).code, Code::Cancelled);
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn work_that_finishes_while_the_run_is_being_stopped_is_still_delivered() {
        let done = RefCell::new(Vec::new());
        let error = run(
            2,
            2,
            &AtomicBool::new(false),
            |job, _, _: &mut dyn FnMut(())| {
                if job == 0 {
                    // (Long enough for the other worker to have started.)
                    thread::sleep(Duration::from_millis(60));
                    return Err(anyhow::anyhow!("broke soon"));
                }
                thread::sleep(Duration::from_millis(250));
                Ok(job)
            },
            |update: Update<(), usize>| {
                if let Update::Done(job, _) = update {
                    done.borrow_mut().push(job);
                }
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "broke soon");
        assert_eq!(done.into_inner(), [1]);
    }

    #[test]
    fn nothing_to_do_is_fine() {
        run(
            0,
            3,
            &AtomicBool::new(false),
            |_, _, _: &mut dyn FnMut(())| Ok(()),
            |_: Update<(), ()>| Ok(()),
        )
        .unwrap();
    }

    #[test]
    fn a_job_that_says_nothing_still_has_its_start_told_and_the_clock_ticked_while_it_runs() {
        let (started, ticks) = (RefCell::new(Vec::new()), RefCell::new(0));
        run(
            1,
            1,
            &AtomicBool::new(false),
            |_, stop, _: &mut dyn FnMut(())| {
                busy(Duration::from_millis(1300), stop);
                Ok(())
            },
            |update: Update<(), ()>| {
                match update {
                    Update::Started(job) => started.borrow_mut().push(job),
                    Update::Tick => *ticks.borrow_mut() += 1,
                    _ => {}
                }
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(started.take(), [0]);
        assert!(*ticks.borrow() >= 2, "{} ticks", ticks.borrow());
    }
}
