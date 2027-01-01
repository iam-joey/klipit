//! "Clean voice": steady background noise taken out of the voice, and its loud and quiet parts brought near each other, before it
//! is levelled to -14 LUFS. Every step is an ffmpeg filter, so it costs no call to any service.
//!
//! The noise is taken out by RNNoise (ffmpeg's `arnndn`), with the network RNNoise 0.1.1 ships (BSD-3-Clause,
//! models/RNNOISE-LICENSE.txt), built into the program. It was picked by measurement over ffmpeg's `afftdn` and `anlmdn`,
//! which left a fan, a street and room noise much as they were. It takes out noise, not other people: voices in the room stay.

use std::path::Path;

use anyhow::{Context, Result};

use super::mix::{ffmpeg, loudness};
use crate::clips::{Clean, Voice};
use crate::export::stage::filter_path;
use crate::paths;

const MODEL: &[u8] = include_bytes!("../../../../models/rnnoise.rnnn");

/// The rate the network works at.
const RATE: u32 = 48_000;
/// How many samples at [`RATE`] `arnndn` puts the sound back by (10 ms): they are cut off its front and given back at its end, so
/// that the words stay with the lips.
const DELAY: u32 = 480;
/// What "light" takes of the network's answer: the rest is the sound as it was, which keeps the voice's own air.
const LIGHT_MIX: f64 = 0.85;
/// "Strong" also turns down what is left between words, to a quarter.
const GATE: &str = "agate=threshold=0.006:ratio=2:range=0.25:attack=5:release=250,";
/// Brings quiet stretches up (by at most 6 times) and loud ones down, slowly enough that words keep their shape; what is below
/// the edges are treated like the middle (`b=1`), so the opening and the words before a pause are not turned down.
const EVEN: &str = "dynaudnorm=f=300:g=11:p=0.9:m=6:r=0.15:b=1,";

/// The filters that do what `voice` asks, each followed by a comma (none when it asks for nothing). The network is written into
/// `dir`, which has to last as long as the filters are used.
pub(super) fn filters(voice: Option<Voice>, dir: &Path) -> Result<String> {
    let Some(voice) = voice else {
        return Ok(String::new());
    };
    let mut filters = String::new();
    if voice.clean != Clean::Off {
        let model = dir.join("rnnoise.rnnn");
        std::fs::write(&model, MODEL).with_context(|| format!("could not write {}", model.display()))?;
        let mix = if voice.clean == Clean::Light { format!(":mix={LIGHT_MIX}") } else { String::new() };
        // The highpass takes the rumble under any voice, which the network leaves.
        filters = format!(
            "aresample={RATE},highpass=f=80,arnndn=m={}{mix},atrim=start_sample={DELAY},asetpts=PTS-STARTPTS,apad=pad_len={DELAY},",
            filter_path(&model.to_string_lossy())
        );
        if voice.clean == Clean::Strong {
            filters.push_str(GATE);
        }
    }
    if voice.level {
        filters.push_str(EVEN);
    }
    Ok(filters)
}

/// A small mono sound file at `out` (`.m4a`) of `length` seconds of `input` from `start`, as `voice` makes it sound, as loud as that
/// stretch is now: the editor's "after", to hear against the sound as it was without one being louder than the other.
pub fn proxy(voice: Voice, input: &Path, (start, length): (f64, f64), out: &Path) -> Result<()> {
    paths::in_scratch_dir("voice-proxy", |dir| {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let (raw, cleaned) = (dir.join("raw.wav"), dir.join("cleaned.wav"));
        let filters = filters(Some(voice), dir)?;
        let (start, length) = (format!("{:.3}", start.max(0.0)), format!("{length:.3}"));
        // A gap in the source's sound is kept as silence, so that the words stay with the picture.
        ffmpeg(&[
            "-ss", &start, "-t", &length, "-i", &text(input), "-vn", "-af", "aresample=async=1:first_pts=0,aformat=channel_layouts=mono",
            "-ar", "48000", "-c:a", "pcm_f32le", &text(&raw),
        ])?;
        ffmpeg(&["-i", &text(&raw), "-af", &format!("{filters}anull"), "-ar", "48000", "-c:a", "pcm_f32le", &text(&cleaned)])?;
        let ((was, _), (now, _)) = (loudness(&raw)?, loudness(&cleaned)?);
        // Silence measures as -70 or less, and has no loudness to match.
        let gain = if was > -60.0 && now > -60.0 { was - now } else { 0.0 };
        ffmpeg(&[
            "-i", &text(&cleaned), "-af", &format!("volume={gain:.3}dB,alimiter=limit=0.891:level=disabled"),
            "-c:a", "aac", "-b:a", "48k", "-movflags", "+faststart", &text(out),
        ])?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::in_scratch_dir;
    use crate::process::find_binary;

    #[test]
    fn nothing_asked_for_is_no_filter() {
        in_scratch_dir("voice-test", |dir| {
            assert_eq!(filters(None, dir)?, "");
            assert_eq!(filters(Some(Voice::default()), dir)?, "");
            assert!(filters(Some(Voice { clean: Clean::Off, level: true }), dir)?.starts_with("dynaudnorm="));
            let light = filters(Some(Voice::AI_EDIT), dir)?;
            assert!(light.contains("arnndn=m=") && light.contains(":mix=0.85") && !light.contains("agate") && light.ends_with(EVEN));
            let strong = filters(Some(Voice { clean: Clean::Strong, level: false }), dir)?;
            assert!(strong.contains("agate") && !strong.contains("mix=") && !strong.contains("dynaudnorm"));
            Ok(())
        })
        .unwrap();
    }

    /// The network puts the sound back by 10 ms, which the filters take off again: a sound that starts at one second still does,
    /// and the whole is as long as it was.
    #[test]
    fn cleaning_keeps_the_sound_in_time() {
        if find_binary("ffmpeg").is_none() {
            return;
        }
        in_scratch_dir("voice-test", |dir| {
            let samples = |file: &Path, clean: Clean| -> Result<Vec<i16>> {
                let out = dir.join("out.raw");
                let chain = filters(Some(Voice { clean, level: false }), dir)?;
                ffmpeg(&["-i", &file.to_string_lossy(), "-af", &format!("{chain}anull"), "-ac", "1", "-ar", "48000", "-f", "s16le", &out.to_string_lossy()])?;
                Ok(std::fs::read(out)?.as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect())
            };
            // A buzz with many overtones, as a voice has, from the first second on.
            let file = dir.join("buzz.wav");
            ffmpeg(&[
                "-f", "lavfi", "-i", "aevalsrc='if(gte(t,1),0.25*(sin(2*PI*150*t)+sin(2*PI*300*t)/2+sin(2*PI*450*t)/3+sin(2*PI*600*t)/4+sin(2*PI*750*t)/5),0)':d=3:s=48000",
                &file.to_string_lossy(),
            ])?;
            let onset = |sound: &[i16]| sound.iter().position(|sample| sample.unsigned_abs() > 1500).unwrap_or(sound.len());
            let was = samples(&file, Clean::Off)?;
            for clean in [Clean::Light, Clean::Strong] {
                let now = samples(&file, clean)?;
                assert!(now.len().abs_diff(was.len()) <= 960, "{clean:?}: {} against {}", now.len(), was.len());
                // Within 4 ms.
                assert!(onset(&now).abs_diff(onset(&was)) <= 192, "{clean:?}: starts at {} against {}", onset(&now), onset(&was));
            }
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn the_editors_after_is_the_same_stretch_as_loud_as_it_was() {
        if find_binary("ffmpeg").is_none() {
            return;
        }
        in_scratch_dir("voice-test", |dir| {
            let (file, out) = (dir.join("source.wav"), dir.join("after.m4a"));
            ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=220:duration=8", "-af", "tremolo=f=3:d=0.8,volume=0.3", "-ar", "48000", &file.to_string_lossy()])?;
            proxy(Voice { clean: Clean::Off, level: true }, &file, (1.0, 5.0), &out)?;
            let wav = dir.join("after.wav");
            ffmpeg(&["-i", &out.to_string_lossy(), "-c:a", "pcm_f32le", &wav.to_string_lossy()])?;
            let (was, _) = loudness(&file)?;
            let (now, _) = loudness(&wav)?;
            assert!((was - now).abs() < 1.0, "{was} against {now}");
            let seconds = (std::fs::metadata(&wav)?.len() as f64 - 100.0) / (48_000.0 * 4.0);
            assert!((seconds - 5.0).abs() < 0.1, "{seconds}");
            Ok(())
        })
        .unwrap();
    }

    /// Security review M1: one steady voice, with one pause of 2 s, evened out: it must stay steady. At c8ec34b its first second is
    /// 10 dB under the rest and the words next to the pause 18 dB under (`t=0.015` lets a pause's gain of 1 spread 1.6 s to each
    /// side, and with no `b=1` the gain fades in and out at the ends). FAILS at c8ec34b.
    #[test]
    fn review_evening_does_not_turn_down_the_start_or_the_words_round_a_pause() {
        if find_binary("ffmpeg").is_none() {
            return;
        }
        in_scratch_dir("voice-test", |dir| {
            let (file, out) = (dir.join("steady.wav"), dir.join("even.raw"));
            ffmpeg(&["-f", "lavfi", "-i", "aevalsrc='if(between(t,5,7),0,0.06*sin(2*PI*220*t))':d=12:s=48000", &file.to_string_lossy()])?;
            let chain = filters(Some(Voice { clean: Clean::Off, level: true }), dir)?;
            ffmpeg(&["-i", &file.to_string_lossy(), "-af", &format!("{chain}anull"), "-ac", "1", "-ar", "48000", "-f", "s16le", &out.to_string_lossy()])?;
            let sound: Vec<f64> = std::fs::read(out)?.as_chunks::<2>().0.iter().map(|pair| f64::from(i16::from_le_bytes(*pair))).collect();
            let decibels = |at: f64| {
                let stretch = &sound[(at * 48_000.0) as usize..((at + 0.2) * 48_000.0) as usize];
                10.0 * (stretch.iter().map(|sample| sample * sample).sum::<f64>() / stretch.len() as f64).log10()
            };
            let heard: Vec<(f64, f64)> = [0.1, 3.0, 4.5, 7.1, 9.0].into_iter().map(|at| (at, decibels(at).round())).collect();
            let (low, high) = heard.iter().fold((f64::MAX, f64::MIN), |(low, high), (_, level)| (low.min(*level), high.max(*level)));
            assert!(high - low <= 3.0, "(second, dB): {heard:?}");
            Ok(())
        })
        .unwrap();
    }
}
