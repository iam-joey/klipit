//! Making the bed: the track cut to the clip (from its offset, looped or ended with the track, with fades), set against
//! the voice, and pulled down by it.
//!
//! The ducking is keyed by the voice, which is already finished when the bed is made, so it needs no guessing: the voice's
//! level is followed in 10 ms steps, a step is speech when it is within 30 dB of the voice's usual loudness, and speech is
//! held for a fifth of a second after it ends so that the pauses between words do not make the music breathe. The bed
//! then follows one of three levels, in dB against the voice: while someone speaks it is `level`; in a pause it rests
//! `duck` above that; and in a stretch with no voice for over half a second it rises `swell` more. The change between the
//! levels is smooth (quick on the way down, and starting a little before the voice does, slow on the way up).
//! The bed also has a gentle dip where the voice carries its words (2.5 kHz), so that it stays clear at the same level.
//!
//! "Against the voice" is loudness as LUFS measures it (K-weighted), over the steps where someone speaks, so that a bed with
//! a lot of sub-bass is not set too loud or too quiet by the ear's standards. The bed's peaks are held to a sane height over
//! its loudness, so that the final limiter, which works on the voice and the bed together, does not pump the voice.

use std::path::Path;

use anyhow::Result;

use super::dsp::{db, decode, energy, k_weighted, mono, Biquad, RATE};
use crate::clips::{Music, Rise};

/// The control rate: one level every 10 ms.
const STEP: f64 = 0.010;
/// A step is speech when it is this many dB or less under the voice's 90th-percentile step.
const SPEECH_RANGE: f64 = 30.0;
/// ... and never counts when quieter than this (dB of mean square).
const SILENCE: f64 = -70.0;
/// Speech holds this long after the last loud step, so that the gaps between words stay speech.
const HOLD: f64 = 0.2;
/// The bed starts going down this long before the voice comes in.
const LOOKAHEAD: f64 = 0.08;
/// Time constants (seconds) of the level's change: down when the voice comes, up when it stops, up for the swell.
const ATTACK: f64 = 0.06;
const RELEASE: f64 = 0.2;
const SWELL_RISE: f64 = 0.7;
/// How fast a rise comes up in a pause: quicker than the swell, so that it is at its peak where the voice ends.
const RISE_COMES: f64 = 0.25;
/// A stretch without voice this long is a long pause: the swell starts.
const LONG_PAUSE: f64 = 0.6;
/// The dip where the voice speaks: centre, width and depth.
const POCKET_HZ: f64 = 2500.0;
const POCKET_Q: f64 = 0.8;
const POCKET_DB: f64 = -3.0;
/// Where a looped track starts over it fades out and in over this long, so that the seam makes no click.
const SEAM: f64 = 0.12;
/// The bed's loudest peaks are held this many dB over its own loudness (and its pause level). A track mastered for a speaker is already under that; a
/// bare synthesised bed (a kick and a bass note, little else) is not, and its peaks would make the final limiter pump the voice.
const CREST_DB: f64 = 15.0;
/// The limiter looks this far ahead (seconds), and lets go over the release.
const LIMIT_AHEAD: f64 = 0.005;
const LIMIT_RELEASE: f64 = 0.08;
/// While someone speaks, a bed that rises goes no more than this many dB above its level, so that the words stay clear to the last one; the rest of
/// the rise is in the pauses and after the last word.
const RISE_SPEECH_DB: f64 = 3.0;
/// A rising bed that ends where the voice does is faded out over no more than this long (milliseconds), not over the usual 1.2 s: the clip ends on the music.
const RISE_FADE_OUT_MS: u32 = 250;
/// A track is read as far as this many seconds.
const LONGEST: f64 = 900.0;

/// Where the pieces of the bed come from: the part of the clip's clock each covers and where in the track it starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub from_track: f64,
    pub on_clip: f64,
    pub seconds: f64,
}

/// The pieces of a bed that must cover `seconds` of the clip, from `offset` into a track `track_seconds` long. The first runs to the
/// end of the track; with `looped` each next one is the whole track from its start. An offset past the end wraps round.
pub fn pieces(offset: f64, track_seconds: f64, seconds: f64, looped: bool) -> Vec<Piece> {
    if track_seconds <= 0.0 {
        return Vec::new();
    }
    let start = if looped {
        offset % track_seconds
    } else {
        offset
    };
    let mut made = Vec::new();
    let mut on_clip = 0.0;
    let mut from_track = start;
    while on_clip < seconds && from_track < track_seconds {
        let length = (track_seconds - from_track).min(seconds - on_clip);
        made.push(Piece {
            from_track,
            on_clip,
            seconds: length,
        });
        on_clip += length;
        from_track = 0.0;
        if !looped {
            break;
        }
    }
    made
}

/// The speech of a voice (mono samples): a flag for each 10 ms step.
pub fn speech(voice: &[f32]) -> Vec<bool> {
    let step = (f64::from(RATE) * STEP) as usize;
    // The voice is read through a high-pass at 100 Hz, so that a hum or a thump is not taken for speech.
    let levels: Vec<f64> = energy(&Biquad::high_pass(100.0, RATE).run(voice), step)
        .into_iter()
        .map(db)
        .collect();
    let mut sorted = levels.clone();
    sorted.sort_by(f64::total_cmp);
    let loud = sorted
        .get(sorted.len() * 9 / 10)
        .copied()
        .unwrap_or(SILENCE);
    let bar = (loud - SPEECH_RANGE).max(SILENCE);
    let hold = (HOLD / STEP) as usize;
    let mut left = 0;
    levels
        .iter()
        .map(|level| {
            if *level > bar {
                left = hold;
                true
            } else if left > 0 {
                left -= 1;
                true
            } else {
                false
            }
        })
        .collect()
}

/// Speech seen a little early, so that the bed is already down when the first word is said.
fn early(speech: &[bool]) -> Vec<bool> {
    let ahead = (LOOKAHEAD / STEP) as usize;
    (0..speech.len())
        .map(|at| {
            speech[at..(at + ahead + 1).min(speech.len())]
                .iter()
                .any(|&on| on)
        })
        .collect()
}

/// How far above its speech level the bed is meant to be at each step, in dB (0 while someone speaks), before smoothing.
fn targets(speech: &[bool], music: &Music) -> Vec<f64> {
    let long = (LONG_PAUSE / STEP) as usize;
    let early = early(speech);
    let mut quiet = 0usize;
    early
        .iter()
        .map(|&speaking| {
            if speaking {
                quiet = 0;
                0.0
            } else {
                quiet += 1;
                music.duck + if quiet >= long { music.swell } else { 0.0 }
            }
        })
        .collect()
}

/// A level that goes to its target with these time constants (seconds) when it falls and when it rises.
fn follow(targets: &[f64], fall: f64, rise: f64, start: f64) -> Vec<f64> {
    let coefficient = |time: f64| 1.0 - (-STEP / time).exp();
    let (down, up) = (coefficient(fall), coefficient(rise));
    let mut level = start;
    targets
        .iter()
        .map(|&target| {
            level += (target - level) * if target < level { down } else { up };
            level
        })
        .collect()
}

/// The bed's level at each step against its speech level, in dB: 0 while someone speaks, up to `duck` in a pause and
/// `duck + swell` in a long one.
pub fn gains(speech: &[bool], music: &Music) -> Vec<f64> {
    let wanted = targets(speech, music);
    // The pause level and the swell change at their own speeds, so that the swell is slow to come and quick to go.
    let pause: Vec<f64> = wanted.iter().map(|t| t.min(music.duck)).collect();
    let extra: Vec<f64> = wanted.iter().map(|t| (t - music.duck).max(0.0)).collect();
    let (pause, extra) = (
        follow(&pause, ATTACK, RELEASE, 0.0),
        follow(&extra, ATTACK, SWELL_RISE, 0.0),
    );
    pause.iter().zip(&extra).map(|(a, b)| a + b).collect()
}

/// How far above its speech level a bed that rises is wanted at each step because of the rise, in dB: nothing until the rise starts
/// (`rise.seconds` before the voice ends, `voice_seconds` into the clip), then an eased climb to `rise.peak` (against the voice, as `level` is)
/// where the voice ends, held after it. While someone speaks it is held to [`RISE_SPEECH_DB`]; it comes up in the pauses at the speed of the
/// swell and goes down quickly when the voice comes back.
pub fn rise_gains(speech: &[bool], rise: &Rise, level: f64, voice_seconds: f64) -> Vec<f64> {
    let (start, total) = ((voice_seconds - rise.seconds).max(0.0), rise.peak - level);
    let wanted: Vec<f64> = early(speech)
        .iter()
        .enumerate()
        .map(|(step, &speaking)| {
            let done =
                ((step as f64 * STEP - start) / (voice_seconds - start).max(STEP)).clamp(0.0, 1.0);
            let climb = total * done * done * (3.0 - 2.0 * done);
            if speaking {
                climb.min(RISE_SPEECH_DB)
            } else {
                climb
            }
        })
        .collect();
    follow(&wanted, ATTACK, RISE_COMES, 0.0)
}

/// Multiplies `bed` (stereo) by a gain in dB for each 10 ms step; between two steps the level in dB is a straight line.
fn apply_gain(bed: &mut [f32], gain: &[f64]) {
    let per_step = (f64::from(RATE) * STEP) as usize;
    for (index, frame) in bed.chunks_exact_mut(2).enumerate() {
        let (at, share) = (
            index / per_step,
            (index % per_step) as f64 / per_step as f64,
        );
        let here = gain.get(at).copied().unwrap_or(0.0);
        let next = gain.get(at + 1).copied().unwrap_or(here);
        let amount = 10f64.powf((here + (next - here) * share) / 20.0) as f32;
        frame[0] *= amount;
        frame[1] *= amount;
    }
}

/// Makes the ends of `piece` (stereo) fade over [`SEAM`] seconds: the start when `head`, the end when `tail`.
fn seam(piece: &mut [f32], head: bool, tail: bool) {
    let frames = piece.len() / 2;
    let fade = ((SEAM * f64::from(RATE)) as usize).min(frames / 2).max(1);
    for index in 0..fade {
        let k = index as f32 / fade as f32;
        for channel in 0..2 {
            if head {
                piece[index * 2 + channel] *= k;
            }
            if tail {
                piece[(frames - 1 - index) * 2 + channel] *= k;
            }
        }
    }
}

/// The sound of the track under the clip, `seconds` long, stereo, before it is set against the voice: cut from its
/// offset, joined where it starts over (with `looped`), and faded in and out. A track that ends first leaves silence.
fn excerpt(file: &Path, music: &Music, seconds: f64) -> Result<Vec<f32>> {
    let frames = (seconds * f64::from(RATE)).ceil() as usize;
    let mut first = decode(file, music.offset, seconds, 2)?;
    if first.is_empty() && music.looped {
        // The offset is past the end of the track: it wraps round.
        let whole = decode(file, 0.0, LONGEST, 2)?;
        let length = whole.len() / 2;
        if length > 0 {
            let at = (music.offset * f64::from(RATE)) as usize % length;
            first = whole[at * 2..].to_vec();
        }
    }
    let mut parts = vec![first];
    let covered = |parts: &[Vec<f32>]| parts.iter().map(Vec::len).sum::<usize>() / 2;
    if music.looped && covered(&parts) < frames {
        let again = decode(file, 0.0, seconds.min(LONGEST), 2)?;
        while !again.is_empty() && covered(&parts) < frames {
            parts.push(again.clone());
        }
    }
    let count = parts.len();
    let mut sound = Vec::with_capacity(frames * 2);
    for (index, part) in parts.iter_mut().enumerate() {
        seam(part, index > 0, index + 1 < count);
        sound.extend_from_slice(part);
    }
    sound.resize(frames * 2, 0.0);
    let fade = |ms: u32| (f64::from(ms) / 1000.0 * f64::from(RATE)) as usize;
    let (fade_in, fade_out) = (fade(music.fade_in_ms), fade(music.fade_out_ms));
    for index in 0..frames {
        let k_in = if fade_in > 0 {
            (index as f32 / fade_in as f32).min(1.0)
        } else {
            1.0
        };
        let k_out = if fade_out > 0 {
            ((frames - index) as f32 / fade_out as f32).min(1.0)
        } else {
            1.0
        };
        sound[index * 2] *= k_in * k_out;
        sound[index * 2 + 1] *= k_in * k_out;
    }
    Ok(sound)
}

/// Holds the peaks of `bed` (stereo) under `ceiling` without clipping: the gain falls ahead of a peak and recovers slowly.
fn limit(bed: &mut [f32], ceiling: f32) {
    let frames = bed.len() / 2;
    let ahead = ((LIMIT_AHEAD * f64::from(RATE)) as usize).max(1);
    let need: Vec<f32> = bed
        .chunks_exact(2)
        .map(|frame| (ceiling / frame[0].abs().max(frame[1].abs()).max(1e-9)).min(1.0))
        .collect();
    // The lowest gain wanted in the next `ahead` frames (a sliding minimum), then smoothed over the same span so it ramps in.
    let mut lowest = vec![1.0f32; frames];
    let mut window: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    for index in (0..frames).rev() {
        while window.back().is_some_and(|&at| need[at] >= need[index]) {
            window.pop_back();
        }
        window.push_back(index);
        while window.front().is_some_and(|&at| at >= index + ahead) {
            window.pop_front();
        }
        lowest[index] = need[*window.front().unwrap_or(&index)];
    }
    let mut sums = vec![0.0f64; frames + 1];
    for (index, gain) in lowest.iter().enumerate() {
        sums[index + 1] = sums[index] + f64::from(*gain);
    }
    let recover = (1.0 / (LIMIT_RELEASE * f64::from(RATE))) as f32;
    let mut held = 1.0f32;
    for (index, frame) in bed.chunks_exact_mut(2).enumerate() {
        // The mean of the minimum over the `ahead` frames before this one, which never exceeds what each frame needs.
        let from = (index + 1).saturating_sub(ahead);
        let smooth = ((sums[index + 1] - sums[from]) / (index + 1 - from) as f64) as f32;
        let wanted = smooth.min(need[index]);
        held = if wanted < held {
            wanted
        } else {
            (held + recover).min(wanted)
        };
        frame[0] *= held;
        frame[1] *= held;
    }
}

/// What the bed came out as, measured on what is summed with the voice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bed {
    /// The bed against the voice while someone speaks, in dB.
    pub speech_db: f64,
    /// How far the bed is above that in pauses (steps outside speech), in dB. `None` when the voice never stops.
    pub pause_db: Option<f64>,
}

/// The mean square of `samples` (mono) over the steps where `speech` is `pick`.
fn power_at(samples: &[f32], speech: &[bool], pick: bool) -> Option<f64> {
    let step = (f64::from(RATE) * STEP) as usize;
    let (mut total, mut count) = (0.0, 0usize);
    for (chunk, &on) in samples.chunks(step).zip(speech) {
        if on == pick {
            total += chunk.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
            count += chunk.len();
        }
    }
    (count > 0).then(|| total / count as f64)
}

/// The bed for a clip: stereo samples `seconds` long, set against `voice` (stereo, as it is summed). A `seconds` longer
/// than the voice leaves music alone at the end, as over an end card. `file` is the track's sound file.
pub fn make(file: &Path, music: &Music, voice: &[f32], seconds: f64) -> Result<(Vec<f32>, Bed)> {
    let frames = (seconds * f64::from(RATE)).ceil() as usize;
    let mut voice = voice[..voice.len().min(frames * 2)].to_vec();
    // Where the voice ends: a rising bed reaches its peak there (a clip with an end card is longer than its voice).
    let voice_seconds = voice.len() as f64 / 2.0 / f64::from(RATE);
    voice.resize(frames * 2, 0.0);
    let speech = speech(&mono(&voice));
    let gain = gains(&speech, music);
    // The track, with a dip where the voice speaks. A bed that rises and ends where the voice does ends on the music, not in a long fade.
    let mut ended = music.clone();
    if music.rise.is_some() && seconds - voice_seconds < STEP {
        ended.fade_out_ms = ended.fade_out_ms.min(RISE_FADE_OUT_MS);
    }
    let mut bed = excerpt(file, &ended, seconds)?;
    let pocket = Biquad::peaking(POCKET_HZ, POCKET_Q, POCKET_DB, RATE);
    for channel in 0..2 {
        let one: Vec<f32> = bed.iter().skip(channel).step_by(2).copied().collect();
        for (index, value) in pocket.run(&one).into_iter().enumerate() {
            bed[index * 2 + channel] = value;
        }
    }
    // Pulled down by the voice.
    apply_gain(&mut bed, &gain);
    // Set against the voice: both are measured as loudness is (K-weighted) over the steps where someone speaks, and the bed is
    // moved to `level` against the voice.
    let weigh = |samples: &[f32]| k_weighted(&mono(samples));
    let (heard_voice, heard_bed) = (weigh(&voice), weigh(&bed));
    let voice_power = power_at(&heard_voice, &speech, true);
    let bed_power = power_at(&heard_bed, &speech, true)
        .or_else(|| power_at(&heard_bed, &speech, false))
        .unwrap_or(0.0);
    let target = match voice_power {
        Some(voice) if bed_power > 0.0 => voice.sqrt() * 10f64.powf(music.level / 20.0),
        _ => 10f64.powf(music.level / 20.0),
    };
    // Moved to the level, its peaks held to a sane height over its loudness (see CREST_DB); holding them takes some loudness
    // off, so it is moved again to make up for it, a few times, until it sits where it was meant to.
    let ceiling = (target * 10f64.powf((CREST_DB + music.duck + music.swell) / 20.0)) as f32;
    let mut scale = if bed_power > 0.0 {
        target / bed_power.sqrt()
    } else {
        target
    };
    let shaped = bed.clone();
    let mut heard_bed = Vec::new();
    for _ in 0..6 {
        bed.copy_from_slice(&shaped);
        bed.iter_mut().for_each(|sample| *sample *= scale as f32);
        limit(&mut bed, ceiling);
        heard_bed = weigh(&bed);
        match power_at(&heard_bed, &speech, true).or_else(|| power_at(&heard_bed, &speech, false)) {
            Some(now) if now > 0.0 && (target / now.sqrt() - 1.0).abs() > 0.01 => {
                scale *= target / now.sqrt()
            }
            _ => break,
        }
    }
    // The rise comes after the bed is set against the voice, so that it does not change where the bed sits for the rest of the clip: it is
    // the larger of what the bed would be doing anyway and the rise, and its peaks are held over the louder bed.
    if let Some(rise) = &music.rise {
        let extra: Vec<f64> = rise_gains(&speech, rise, music.level, voice_seconds.min(seconds))
            .iter()
            .zip(&gain)
            .map(|(wanted, now)| (wanted - now).max(0.0))
            .collect();
        apply_gain(&mut bed, &extra);
        limit(
            &mut bed,
            (f64::from(ceiling) * 10f64.powf(extra.iter().copied().fold(0.0, f64::max) / 20.0))
                as f32,
        );
        heard_bed = weigh(&bed);
    }
    let speech_power = power_at(&heard_bed, &speech, true);
    let pause_power = power_at(&heard_bed, &speech, false);
    let report = Bed {
        speech_db: speech_power
            .zip(voice_power)
            .map_or(music.level, |(bed, voice)| db(bed) - db(voice)),
        pause_db: pause_power
            .zip(speech_power)
            .map(|(pause, spoken)| db(pause) - db(spoken)),
    };
    Ok((bed, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::media::tool;
    use crate::process::scratch;

    fn spans(flags: &[bool]) -> Vec<(usize, usize)> {
        let mut made = Vec::new();
        let mut from = None;
        for (at, &on) in flags.iter().enumerate().chain([(flags.len(), &false)]) {
            match (on, from) {
                (true, None) => from = Some(at),
                (false, Some(start)) => {
                    made.push((start, at));
                    from = None;
                }
                _ => {}
            }
        }
        made
    }

    /// Speech from `from` to `to` seconds (a tone with a wobble), in a voice `total` seconds long, as stereo.
    fn voice(total: f64, talks: &[(f64, f64)]) -> Vec<f32> {
        let rate = f64::from(RATE);
        (0..(total * rate) as usize)
            .flat_map(|index| {
                let t = index as f64 / rate;
                let on = talks.iter().any(|(from, to)| (*from..*to).contains(&t));
                let value = if on {
                    ((std::f64::consts::TAU * 220.0 * t).sin()
                        * (0.5 + 0.5 * (t * 17.0).sin().abs())
                        * 0.2) as f32
                } else {
                    0.0
                };
                [value, value]
            })
            .collect()
    }

    #[test]
    fn speech_is_found_with_the_gaps_between_words_held_and_a_real_pause_left_open() {
        // Two stretches of speech, 0.1 s apart (a breath between words) and then 2 s apart.
        let flags = speech(&mono(&voice(8.0, &[(1.0, 2.0), (2.1, 3.0), (5.0, 6.0)])));
        let found = spans(&flags);
        // The short gap is bridged and the speech holds a fifth of a second after the word: 1.0 to 3.2, then 5.0 to 6.2.
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            (found[0].0 as f64 * STEP - 1.0).abs() < 0.03
                && (found[0].1 as f64 * STEP - 3.2).abs() < 0.05
        );
        assert!((found[1].1 as f64 * STEP - 6.2).abs() < 0.05);
    }

    #[test]
    fn the_bed_sits_at_its_levels_ducks_before_the_voice_and_swells_only_in_long_pauses() {
        let music = Music::new("x");
        // Speech for 2 s, a 0.5 s pause (short), speech 2 s, then 4 s with no voice.
        let mut flags = vec![false; 100];
        flags.extend(vec![true; 200]);
        flags.extend(vec![false; 50]);
        flags.extend(vec![true; 200]);
        flags.extend(vec![false; 400]);
        let gain = gains(&flags, &music);
        let at = |seconds: f64| gain[(seconds / STEP) as usize];
        // While someone speaks the bed is at its level (0 above it), in a short pause it has not got far (a pause that short
        // is no more than a breath), and in the long pause it settles on duck + swell.
        assert!(
            at(2.9).abs() < 0.01 && at(5.0).abs() < 0.01,
            "{} {}",
            at(2.9),
            at(5.0)
        );
        assert!(at(3.3) < music.duck, "{}", at(3.3));
        assert!(
            (at(8.9) - (music.duck + music.swell)).abs() < 0.2,
            "{}",
            at(8.9)
        );
        // No pumping: the level never moves faster than a few dB in a step, and in a pause it only rises.
        let steepest = gain
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f64::max);
        assert!(steepest < 1.0, "{steepest} dB in 10 ms");
        let rising = gain[(7.2 / STEP) as usize..]
            .windows(2)
            .all(|w| w[1] >= w[0] - 1e-9);
        assert!(rising);
        // It starts down before the voice comes in again: at 0.05 s before the second speech the bed is already falling.
        let before = gain[(3.45 / STEP) as usize] - gain[(3.55 / STEP) as usize];
        assert!(before > 0.0, "{before}");
        // The settings are the knobs: no duck and no swell is a flat bed, a deeper duck a bigger rise.
        let flat = Music {
            duck: 0.0,
            swell: 0.0,
            ..music.clone()
        };
        assert!(gains(&flags, &flat).iter().all(|g| g.abs() < 1e-9));
        let deep = Music { duck: 9.0, ..music };
        assert!(gains(&flags, &deep)[(8.9 / STEP) as usize] > at(8.9) + 5.0);
    }

    #[test]
    fn the_pieces_of_the_bed_follow_the_track_from_the_offset_and_start_over_when_it_ends() {
        let whole =
            |from: f64, track: f64, clip: f64, looped: bool| pieces(from, track, clip, looped);
        let one = whole(2.0, 10.0, 5.0, true);
        assert_eq!(
            one,
            vec![Piece {
                from_track: 2.0,
                on_clip: 0.0,
                seconds: 5.0
            }]
        );
        let over = whole(8.0, 10.0, 15.0, true);
        assert_eq!(
            over,
            vec![
                Piece {
                    from_track: 8.0,
                    on_clip: 0.0,
                    seconds: 2.0
                },
                Piece {
                    from_track: 0.0,
                    on_clip: 2.0,
                    seconds: 10.0
                },
                Piece {
                    from_track: 0.0,
                    on_clip: 12.0,
                    seconds: 3.0
                },
            ]
        );
        // Not looped: it ends with the track. An offset past the end wraps only when looped.
        assert_eq!(whole(8.0, 10.0, 15.0, false).len(), 1);
        assert_eq!(whole(23.0, 10.0, 2.0, true)[0].from_track, 3.0);
        assert!(whole(0.0, 0.0, 2.0, true).is_empty());
    }

    fn tone_file(folder: &Path, name: &str, hz: u32, seconds: u32) -> Option<std::path::PathBuf> {
        tool("ffmpeg").ok()?;
        let file = folder.join(name);
        let output = std::process::Command::new(tool("ffmpeg").ok()?)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!(
                "sine=frequency={hz}:duration={seconds}:sample_rate=48000"
            ))
            .arg(&file)
            .output()
            .ok()?;
        output.status.success().then_some(file)
    }

    #[test]
    fn the_bed_is_set_against_the_voice_swells_in_the_pause_and_fades_at_both_ends() {
        let folder = scratch("music-bed");
        let Some(track) = tone_file(&folder, "bed.wav", 110, 4) else {
            return;
        };
        // 14 s of clip over a 4 s track: it starts over (looped). Speech 1 to 6 s and 8 to 10 s; the last 4 s have no voice.
        let voice = voice(14.0, &[(1.0, 6.0), (8.0, 10.0)]);
        let mut music = Music::new("x");
        music.level = -6.0;
        let (bed, report) = make(&track, &music, &voice, 14.0).unwrap();
        assert_eq!(bed.len(), 14 * RATE as usize * 2);
        // Against the voice while it speaks: -6 dB, within half a dB.
        assert!((report.speech_db + 6.0).abs() < 0.5, "{report:?}");
        // In the pauses the bed is above that: duck (3) and more in the long ones, so the average is a few dB up.
        let pause = report.pause_db.unwrap();
        assert!((2.0..7.5).contains(&pause), "{pause}");
        // Faded in at the start and out at the end.
        let level = |from: f64, to: f64| {
            let part =
                &bed[(from * f64::from(RATE)) as usize * 2..(to * f64::from(RATE)) as usize * 2];
            (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64).sqrt()
        };
        assert!(level(0.0, 0.05) < level(0.5, 0.55) * 0.5);
        assert!(level(13.95, 14.0) < level(13.0, 13.05) * 0.2);
        // No sample beyond full scale, none missing, and the same bed twice is the same.
        assert!(bed.iter().all(|s| s.abs() < 1.0));
        assert_eq!(make(&track, &music, &voice, 14.0).unwrap().0, bed);
        // As loud as the voice for a music-led clip: 0 dB.
        music.level = 0.0;
        assert!(
            make(&track, &music, &voice, 14.0)
                .unwrap()
                .1
                .speech_db
                .abs()
                < 0.5
        );
    }

    #[test]
    fn a_rise_waits_for_its_start_stays_a_few_db_over_speech_and_climbs_in_the_pauses_to_its_peak()
    {
        let rise = Rise {
            peak: -2.0,
            seconds: 5.0,
        };
        // 20 s of clip: speech to 17 s with a one second pause at 12 s, then 3 s of nothing.
        let mut flags = vec![true; 1200];
        flags.extend(vec![false; 100]);
        flags.extend(vec![true; 500]);
        flags.extend(vec![false; 200]);
        let gain = rise_gains(&flags, &rise, -13.0, 20.0);
        let at = |seconds: f64| gain[(seconds / STEP) as usize];
        // Nothing before the rise starts, 5 s before the voice ends (15 s); under speech it never goes past a few dB, even at the end of the voice.
        assert!(
            gain[..(14.9 / STEP) as usize].iter().all(|g| *g < 0.01),
            "{}",
            at(14.9)
        );
        assert!(gain[..(17.0 / STEP) as usize]
            .iter()
            .all(|g| *g <= RISE_SPEECH_DB + 1e-9));
        assert!(
            at(16.5) > 0.2,
            "it has started under the words: {}",
            at(16.5)
        );
        // After the last word it climbs to the peak: -2 against a bed that sits at -13 is 11 dB.
        assert!((at(19.99) - 11.0).abs() < 0.3, "{}", at(19.99));
        assert!(
            gain[(17.3 / STEP) as usize..]
                .windows(2)
                .all(|w| w[1] >= w[0] - 1e-9),
            "it only goes up after the last word"
        );
        // No pumping: nothing moves faster than a few dB in a step.
        assert!(
            gain.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f64::max)
                < 1.0
        );
        // A short clip starts its rise at once, and a clip with a voice shorter than the rise still reaches the peak where the voice ends.
        let short = rise_gains(&vec![false; 300], &rise, -13.0, 3.0);
        assert!(short[0].abs() < 1e-9 && (short[299] - 11.0).abs() < 0.5 && short[100] > 0.0);
    }

    #[test]
    fn a_rising_bed_is_the_steady_bed_until_the_rise_then_climbs_while_the_voice_stays_clear_and_ends_on_the_music(
    ) {
        let folder = scratch("music-bed-rise");
        let Some(track) = tone_file(&folder, "bed.wav", 110, 30) else {
            return;
        };
        // 24 s: the voice talks 1 to 21 s with a breath at 11 s; then 3 s of nothing, as at the end of a clip.
        let voice = voice(24.0, &[(1.0, 11.0), (11.2, 21.0)]);
        let mut steady = Music::new("x");
        steady.level = -13.0;
        let mut rising = steady.clone();
        rising.rise = Some(Rise {
            peak: -2.0,
            seconds: 6.0,
        });
        let (flat, flat_report) = make(&track, &steady, &voice, 24.0).unwrap();
        let (bed, report) = make(&track, &rising, &voice, 24.0).unwrap();
        let sample = |_: &[f32], second: f64| (second * f64::from(RATE)) as usize * 2;
        // Where the bed is before the rise (18 s on) it is the same as the steady one, sample for sample, and it sits where it was set.
        assert_eq!(bed[..sample(&bed, 17.8)], flat[..sample(&flat, 17.8)]);
        assert!(
            (report.speech_db + 13.0).abs() < 0.6 && (flat_report.speech_db + 13.0).abs() < 0.5,
            "{report:?} {flat_report:?}"
        );
        let rms = |bed: &[f32], from: f64, to: f64| {
            let part = &bed[sample(bed, from)..sample(bed, to)];
            (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64).sqrt()
        };
        let db = |a: f64, b: f64| 20.0 * (a / b).log10();
        // Under the last words the bed has come up by no more than about the speech allowance (and a little for the pause smoothing); after the
        // last word it is far above where the steady bed is, and it is at the peak at the end: -2 dB against the voice, 11 dB over where it sat.
        let voice_level = rms(&voice, 15.0, 20.0);
        let under_words = db(rms(&bed, 19.0, 20.8), rms(&flat, 19.0, 20.8));
        assert!(
            (0.0..=RISE_SPEECH_DB + 1.0).contains(&under_words),
            "{under_words} dB over the steady bed under the last words"
        );
        let after = db(rms(&bed, 23.3, 23.7), rms(&flat, 23.3, 23.7));
        assert!(
            after > 8.0,
            "{after} dB over the steady bed after the last word"
        );
        // The end is on the music: not faded away (a short fade only), and the bed is not louder than the voice was.
        assert!(
            rms(&bed, 23.5, 23.7) > rms(&bed, 22.0, 22.2) * 0.8
                && rms(&bed, 23.95, 24.0) < rms(&bed, 23.5, 23.7) * 0.4
        );
        assert!(db(rms(&bed, 23.3, 23.7), voice_level) < 0.5);
        // The voice is not buried: under its last words the bed stays at least 6 dB under the voice (the voice's own K-weighted level is what the
        // level is set against; this is the plain level of a bed that tops out a few dB up).
        assert!(db(rms(&bed, 19.0, 20.8), voice_level) < -4.0);
        assert!(bed.iter().all(|s| s.abs() < 1.0));
        // Over an end card the bed carries on at the peak after the voice (7.0 s of clip and card for a 4 s voice) and fades over its own fade-out.
        let short_voice = &voice[..sample(&voice, 4.0)];
        let (carded, _) = make(&track, &rising, short_voice, 7.0).unwrap();
        let (plain, _) = make(&track, &steady, short_voice, 7.0).unwrap();
        assert!(
            db(rms(&carded, 5.0, 5.5), rms(&plain, 5.0, 5.5)) > 4.0,
            "over the card the rising bed is at its peak"
        );
    }

    #[test]
    fn when_the_last_word_is_at_the_very_end_the_rise_still_comes_in_the_breaths_and_the_length_is_the_same(
    ) {
        let folder = scratch("music-bed-rise-late");
        let Some(track) = tone_file(&folder, "bed.wav", 110, 30) else {
            return;
        };
        // 20 s of voice that runs to the very end, with breaths of 0.7 s at 15.5 s and 18 s.
        let voice = voice(20.0, &[(1.0, 15.5), (16.2, 18.0), (18.7, 20.0)]);
        let mut steady = Music::new("x");
        steady.level = -13.0;
        // The steady bed has the same short end fade as the rising one (which ends where the voice does), so that the two are compared like for like.
        steady.fade_out_ms = RISE_FADE_OUT_MS;
        let mut rising = steady.clone();
        rising.rise = Some(Rise {
            peak: -2.0,
            seconds: 6.0,
        });
        let (flat, _) = make(&track, &steady, &voice, 20.0).unwrap();
        let (bed, _) = make(&track, &rising, &voice, 20.0).unwrap();
        assert_eq!(bed.len(), flat.len(), "the rise changes no length");
        let rms = |bed: &[f32], from: f64, to: f64| {
            let part =
                &bed[(from * f64::from(RATE)) as usize * 2..(to * f64::from(RATE)) as usize * 2];
            (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64).sqrt()
        };
        let db = |a: f64, b: f64| 20.0 * (a / b).log10();
        // Under the words in the rise window: at most a few dB over the steady bed.
        let spoken = db(rms(&bed, 18.9, 19.7), rms(&flat, 18.9, 19.7));
        assert!(
            spoken <= RISE_SPEECH_DB + 1.0,
            "{spoken} dB over the steady bed under the last words"
        );
        // In the breaths it comes up, more than under the words; the last one (18.0 to 18.7 s) is the audible one.
        let breath = db(rms(&bed, 18.3, 18.65), rms(&flat, 18.3, 18.65));
        assert!(
            breath > 4.0,
            "{breath} dB over the steady bed in the last breath"
        );
    }

    #[test]
    fn a_bed_that_is_not_looped_ends_with_the_track_and_a_longer_clip_ends_on_music_alone() {
        let folder = scratch("music-bed-end");
        let Some(track) = tone_file(&folder, "bed.wav", 110, 3) else {
            return;
        };
        let mut music = Music::new("x");
        music.looped = false;
        music.fade_out_ms = 0;
        let voice = voice(6.0, &[(0.5, 4.0)]);
        let (bed, _) = make(&track, &music, &voice, 6.0).unwrap();
        let rms = |from: f64, to: f64| {
            let part =
                &bed[(from * f64::from(RATE)) as usize * 2..(to * f64::from(RATE)) as usize * 2];
            (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64).sqrt()
        };
        assert!(rms(1.0, 2.5) > 0.001 && rms(3.5, 6.0) < 1e-6);
        // Over an end card: the clip's voice is 4 s, the bed is made 7 s long; the last 3 s are music alone, and louder than under speech.
        music.looped = true;
        let (bed, report) = make(&track, &music, &voice[..4 * RATE as usize * 2], 7.0).unwrap();
        assert_eq!(bed.len(), 7 * RATE as usize * 2);
        let tail = &bed[5 * RATE as usize * 2..6 * RATE as usize * 2];
        let spoken = &bed[RATE as usize * 2..2 * RATE as usize * 2];
        let power = |part: &[f32]| {
            part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64
        };
        assert!(power(tail) > power(spoken) * 1.5, "{report:?}");
    }
}
