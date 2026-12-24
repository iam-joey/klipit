//! Finds the clips of a video the way the app's "Find clips" button does (the find job of the runner, through its fetch, pick and make lines),
//! and prints the line the progress shows each time it changes, with the seconds since the start. With `--stop-at`, the job is stopped (as
//! the Cancel button stops it) as soon as a line has those words, and how long it then took to end is printed.
//!
//!     CLIPKIT_HOME=<scratch home> cargo run --example find_drive -- <link or file> <podcast|gaming> [--count N] [--stop-at "words"]
//!
//! Whatever the scratch home has for the video already (its sound, transcript, signals, picture) is used as the app would use it.

use std::time::{Duration, Instant};

use clipkit_engine::runner::{FindOptions, Request, Runner};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(input), Some(kind)) = (args.next(), args.next()) else {
        anyhow::bail!(
            "usage: find_drive <link or file> <podcast|gaming> [--count N] [--stop-at \"words\"]"
        );
    };
    let (mut count, mut stop_at) = ("auto".to_string(), None);
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| anyhow::anyhow!("{flag} needs a value"))?;
        match flag.as_str() {
            "--count" => count = value,
            "--stop-at" => stop_at = Some(value.to_lowercase()),
            _ => anyhow::bail!("unknown option {flag}"),
        }
    }
    anyhow::ensure!(
        std::env::var_os("CLIPKIT_HOME").is_some(),
        "set CLIPKIT_HOME to a scratch home"
    );
    clipkit_engine::logging::init("find-drive");

    let options: FindOptions = serde_json::from_value(
        serde_json::json!({"input": input, "content_type": kind, "count": count}),
    )?;
    let runner = Runner::start(|_| {})?;
    // A find that was stopped by killing this program is picked up again by the runner when it starts: carry on with that job.
    let job = match runner.line().into_iter().next() {
        Some(job) => {
            println!("carrying on the job {} from the last run", job.id);
            job
        }
        None => runner.submit(Request::Find(options))?,
    };
    let began = Instant::now();
    let (mut said, mut stopped) = (String::new(), None);
    let end = loop {
        std::thread::sleep(Duration::from_millis(100));
        anyhow::ensure!(
            began.elapsed() < Duration::from_secs(4 * 3600),
            "the find took too long"
        );
        let Some(view) = runner.job(job.id) else {
            continue;
        };
        // What the screen shows: the step that is being worked on and its line, or that the job waits for its turn.
        let line = match view.steps.iter().rev().find(|step| step.note.is_some()) {
            _ if view.waiting.is_some() => "waiting for its turn".to_string(),
            Some(step) => format!(
                "[{}] {}",
                step.label,
                step.note.as_deref().unwrap_or_default()
            ),
            None => view.note.clone().unwrap_or_default(),
        };
        if line != said && !line.is_empty() {
            println!("{:7.1} s  {line}", began.elapsed().as_secs_f64());
            said.clone_from(&line);
            if stopped.is_none()
                && stop_at
                    .as_ref()
                    .is_some_and(|words| line.to_lowercase().contains(words))
            {
                runner.cancel(job.id);
                stopped = Some(Instant::now());
                println!("{:7.1} s  STOP asked for", began.elapsed().as_secs_f64());
            }
        }
        if view.state.is_finished() {
            break view;
        }
    };
    println!(
        "{:7.1} s  ended: {:?}, {} clips",
        began.elapsed().as_secs_f64(),
        end.state,
        end.clips_done
    );
    if let Some(at) = stopped {
        println!(
            "the job ended {:.1} s after the stop was asked for",
            at.elapsed().as_secs_f64()
        );
    }
    if let Some(problem) = &end.problem {
        println!(
            "problem: {} {}",
            problem.message,
            problem.fix.as_deref().unwrap_or_default()
        );
    }
    Ok(())
}
