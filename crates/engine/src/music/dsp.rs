//! The small pieces of signal handling the music module shares: filters, frame levels and decoding a file to samples.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::Result;

use crate::intake::media::{tool, OPEN_ONLY};
use crate::problem::{Code, Problem};
use crate::process::run_bytes;

/// Everything here is stereo or mono at this rate, like the rest of the sound.
pub const RATE: u32 = 48_000;

/// A second-order filter (RBJ cookbook), run sample by sample.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: [b[0] / a[0], b[1] / a[0], b[2] / a[0]],
            a: [a[1] / a[0], a[2] / a[0]],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    pub fn low_pass(hz: f64, rate: u32) -> Self {
        let (cos, alpha) = Self::angle(hz, 0.707, rate);
        Self::new(
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    pub fn high_pass(hz: f64, rate: u32) -> Self {
        let (cos, alpha) = Self::angle(hz, 0.707, rate);
        Self::new(
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    /// A bell: `db` of lift (or cut when below zero) around `hz`.
    pub fn peaking(hz: f64, q: f64, db: f64, rate: u32) -> Self {
        let (cos, alpha) = Self::angle(hz, q, rate);
        let a = 10f64.powf(db / 40.0);
        Self::new(
            [1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a],
            [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a],
        )
    }

    /// The two stages of the K-weighting that loudness (LUFS, ITU-R BS.1770) is measured through, at 48 kHz: a shelf that lifts the
    /// highs a little and a high-pass at 38 Hz. Samples run through both are measured as the ear hears them, which is how a bed
    /// full of sub-bass and a voice are compared fairly.
    pub fn k_weighting() -> [Self; 2] {
        [
            Self::new(
                [1.53512485958697, -2.69169618940638, 1.19839281085285],
                [1.0, -1.69065929318241, 0.73248077421585],
            ),
            Self::new([1.0, -2.0, 1.0], [1.0, -1.99004745483398, 0.99007225036621]),
        ]
    }

    fn angle(hz: f64, q: f64, rate: u32) -> (f64, f64) {
        let w = std::f64::consts::TAU * hz / f64::from(rate);
        (w.cos(), w.sin() / (2.0 * q))
    }

    pub fn tick(&mut self, input: f64) -> f64 {
        let out = self.b[0] * input + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [input, self.x[0]];
        self.y = [out, self.y[0]];
        out
    }

    pub fn run(mut self, samples: &[f32]) -> Vec<f32> {
        samples
            .iter()
            .map(|sample| self.tick(f64::from(*sample)) as f32)
            .collect()
    }
}

/// `samples` run through the K-weighting (see [`Biquad::k_weighting`]); the rate must be [`RATE`].
pub fn k_weighted(samples: &[f32]) -> Vec<f32> {
    let [shelf, high_pass] = Biquad::k_weighting();
    high_pass.run(&shelf.run(samples))
}

/// The mean of the left and right of an interleaved stereo signal.
pub fn mono(stereo: &[f32]) -> Vec<f32> {
    stereo
        .chunks_exact(2)
        .map(|frame| (frame[0] + frame[1]) / 2.0)
        .collect()
}

/// Mean square over each run of `size` samples (the last may be shorter).
pub fn energy(samples: &[f32], size: usize) -> Vec<f64> {
    samples
        .chunks(size)
        .map(|chunk| {
            chunk
                .iter()
                .map(|sample| f64::from(*sample).powi(2))
                .sum::<f64>()
                / chunk.len() as f64
        })
        .collect()
}

pub fn db(power: f64) -> f64 {
    10.0 * power.max(1e-12).log10()
}

/// Decodes `seconds` of `file` from `start` as 32-bit float samples at [`RATE`] with `channels` interleaved.
/// Shorter when the file ends first, empty when `start` is past its end.
pub fn decode(file: &Path, start: f64, seconds: f64, channels: u8) -> Result<Vec<f32>> {
    let mut command = Command::new(tool("ffmpeg")?);
    command
        .args(["-v", "error", "-nostdin"])
        .args(OPEN_ONLY)
        .args([
            "-ss",
            &format!("{start:.4}"),
            "-t",
            &format!("{seconds:.4}"),
            "-i",
        ])
        .arg(file)
        .args([
            "-vn",
            "-ac",
            &channels.to_string(),
            "-ar",
            &RATE.to_string(),
            "-f",
            "f32le",
            "-",
        ]);
    let (ok, bytes, stderr) = run_bytes(&mut command, None, Duration::from_secs(300))?;
    if !ok {
        return Err(Problem::new(
            Code::BadFile,
            format!("The sound file {} cannot be read.", file.display()),
        )
        .fix("Use a WAV, MP3, M4A or similar sound file.")
        .detail(stderr)
        .into());
    }
    Ok(bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect())
}
