//! Everything ffmpeg is made to generate for a clip (a colour, a gradient, a mask, the boxes of an opening, a still picture repeated) is as long as the picture it
//! goes with, and says so. A generated source with no end, or one that ends long before the picture does, can leave ffmpeg waiting at the end of a long clip:
//! these two helpers are how every source is bounded, so that it is said in one place.

use std::path::Path;

/// The filter that ends a generated picture after `frames` frames (at least one).
pub fn end_frames(frames: i64) -> String {
    format!("trim=end_frame={}", frames.max(1))
}

/// The input arguments of a still picture repeated for `frames` frames at `fps` (a second more, so that it never ends before the picture).
pub fn looped_still(file: &Path, fps_text: &str, fps: f64, frames: i64) -> [String; 8] {
    [
        "-loop".into(),
        "1".into(),
        "-framerate".into(),
        fps_text.to_string(),
        "-t".into(),
        format!("{:.3}", frames as f64 / fps + 1.0),
        "-i".into(),
        file.display().to_string(),
    ]
}

/// Whether every generated source of `graph` (a `color`, `gradients`, `nullsrc` or `movie` that starts a chain) and every repeated still of `args` has a bound, for
/// a test over the plans to say.
#[cfg(test)]
pub fn unbounded(args: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    let Some(at) = args.iter().position(|arg| arg == "-filter_complex") else {
        return found;
    };
    for chain in args[at + 1].split(';') {
        let starts = ["color=", "gradients=", "nullsrc=", "movie="]
            .iter()
            .any(|source| chain.starts_with(source));
        if starts && !chain.contains("trim=end_frame=") {
            found.push(chain.to_string());
        }
    }
    for (n, arg) in args.iter().enumerate() {
        if arg == "-loop"
            && !args[n..(n + 8).min(args.len())]
                .iter()
                .any(|next| next == "-t")
        {
            found.push(format!("-loop input at {n}"));
        }
    }
    found
}
