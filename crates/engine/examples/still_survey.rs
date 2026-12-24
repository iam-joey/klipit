//! Asks the still matte (`matte::still`, which the studio's pictures use) of every JPEG or PNG in a folder, and says for each whether somebody could
//! be cut out of it, with how much of the picture they take.
//!
//!     CLIPKIT_HOME=<home> cargo run --example still_survey -- <folder of frames> <width> <height> [threads]
//!
//! With `threads`, that many frames are asked at once, as the studio does when its pictures want several moments of a clip.

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(folder), Some(width), Some(height)) = (args.next(), args.next(), args.next()) else {
        anyhow::bail!("usage: still_survey <folder> <video width> <video height> [threads]");
    };
    let threads: usize = args.next().map_or(Ok(1), |text| text.parse())?;
    let shape: (u32, u32) = (width.parse()?, height.parse()?);
    let mut files: Vec<_> = std::fs::read_dir(&folder)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext == "jpg" || ext == "png")
                && !path.to_string_lossy().ends_with(".matte.png")
        })
        .collect();
    files.sort();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some(file) = files.get(at) else { break };
                let started = std::time::Instant::now();
                let line = match clipkit_engine::matte::still(file, shape) {
                    Ok(Some(_)) => format!(
                        "cut out ({:.0} ms)",
                        started.elapsed().as_secs_f64() * 1000.0
                    ),
                    Ok(None) => "no matte".to_string(),
                    Err(error) => format!("ERROR {error:#}"),
                };
                results.lock().unwrap().push((
                    at,
                    format!("{}: {line}", file.file_name().unwrap().to_string_lossy()),
                ));
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort();
    for (_, line) in &results {
        println!("{line}");
    }
    let cut = results
        .iter()
        .filter(|(_, line)| line.contains("cut out"))
        .count();
    println!("{cut} cut out, {} without a matte", results.len() - cut);
    Ok(())
}
