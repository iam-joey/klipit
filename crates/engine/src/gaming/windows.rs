//! Candidate windows: the stretches of a stream where something was probably happening, found from the signals that are not
//! words (the sound, the chat and, once the picture has been read, the streamer's face and the game's cuts). The model then judges
//! them with the transcript; it is not asked to find them in hours of talk.

use serde::{Deserialize, Serialize};

use super::{audio, chat, gate, lag, segments, visual};

/// A window's peak is this far from the start of the window it gets: setup first, payoff about this many seconds in.
pub const SETUP: f64 = 14.0;
/// And the seconds kept after the peak.
pub const AFTER: f64 = 5.0;
/// Two windows' peaks are at least this far apart.
pub const SPACING: f64 = 30.0;

/// Everything the signals found about a stream, second by second.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Signals {
    pub version: u32,
    pub seconds: usize,
    pub audio: audio::Track,
    pub chat: Option<chat::Track>,
    pub visual: Option<visual::Track>,
    /// How late the chat answers this stream and how far its sound is trusted (measured from the two tracks; see [`lag`]).
    #[serde(default)]
    pub lag: Option<lag::Lag>,
    /// What the picture said when the look at the stream's best windows was finished (see `gaming::look`), as one number: it stands for
    /// the picture in the fingerprint the picks are made from. The picture read later, for the clips that were picked (`gaming::see`),
    /// does not change it, so that picking a video does not make its own picks stale. `None` until the picture was looked at.
    #[serde(default)]
    pub looked: Option<u64>,
    /// What the stream is made of: stretches of play, breaks and chapters that are not the game (see [`segments`]). Empty for signals made before
    /// they were found (they are found when the signals are next read in).
    #[serde(default)]
    pub segments: Vec<segments::Segment>,
    /// For each second, whether it is real play: built from `segments`, not saved. Empty when the stretches are not known (all of it is play).
    #[serde(skip)]
    pub(crate) play: Vec<bool>,
}

/// Why a window is a candidate: the signals that fired and how strongly (0 to 1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Window {
    /// The second of the stream the signals peak at: where the payoff probably is.
    pub peak: f64,
    /// The stretch to read and to clip from: setup, peak, and the reaction after it.
    pub start: f64,
    pub end: f64,
    pub score: f32,
    /// The kinds of signal that fired, strongest first: "scream", "laugh", "burst", "chat", "face", "cuts".
    pub kinds: Vec<String>,
    /// Each of them in words, with its numbers.
    pub reasons: Vec<String>,
}

impl Signals {
    /// What the chat says about the sound: measured when the chat is there and it was not yet.
    pub fn measured(mut self) -> Self {
        let seconds = self.seconds;
        self.play = if self.segments.is_empty() {
            Vec::new()
        } else {
            segments::play_mask(&self.segments, seconds)
        };
        if let Some(visual) = self.visual.as_mut() {
            visual.fit(seconds);
        }
        if self.lag.is_none() {
            if let Some(chat) = &self.chat {
                self.lag = Some(lag::measure(&self.audio, chat));
            }
        }
        self
    }

    /// The seconds the chat answers a moment after, for this stream.
    pub fn delay(&self) -> f64 {
        self.lag.map_or(lag::DEFAULT, |lag| f64::from(lag.seconds))
    }

    fn trust(&self) -> lag::Lag {
        self.lag.unwrap_or_default()
    }

    /// Whether `second` is real play: not a break, and not a chapter that is not the game (see [`segments`]).
    pub fn is_play(&self, second: usize) -> bool {
        self.play.get(second).copied().unwrap_or(true)
    }

    /// The strength of everything that was measured for `second`, from 0 to 1.
    pub fn strength(&self, second: usize) -> f32 {
        if second >= self.seconds || !self.is_play(second) {
            return 0.0;
        }
        let trust = self.trust();
        let sound = (self.audio.strength_weighted(second, &trust.signs) * trust.trust).min(1.0);
        let crowd = self.chat.as_ref().map_or(0.0, |chat| {
            // The crowd answers some seconds late: the chat of a moment later is about this second.
            let later =
                ((second as f64 + self.delay()) as usize).min(chat.seconds().saturating_sub(1));
            chat.heat.get(later).copied().unwrap_or(0.0)
        });
        let face = self
            .visual
            .as_ref()
            .map_or(0.0, |visual| visual.face(second));
        let combined = 1.0
            - (1.0 - sound)
                * (1.0 - (0.9 * crowd * trust.chat_boost()).min(1.0))
                * (1.0 - (0.5 * face * trust.face_boost()).min(1.0));
        // The sound and the crowd agreeing is worth more than either on its own.
        (combined + 0.25 * sound.min(crowd)).clamp(0.0, 1.0)
    }

    /// What is happening at each second itself, with nothing smoothed and nothing late: the sound (as far as the chat bears it out) and the
    /// streamer's face. The chat is left out because it answers seconds later, and a reaction's peak and its end are read from this.
    pub fn live(&self) -> Vec<f32> {
        let trust = self.trust();
        (0..self.seconds)
            .map(|second| {
                if !self.is_play(second) {
                    return 0.0;
                }
                let sound =
                    (self.audio.strength_weighted(second, &trust.signs) * trust.trust).min(1.0);
                let face = self
                    .visual
                    .as_ref()
                    .map_or(0.0, |visual| visual.face(second));
                sound.max(0.8 * face)
            })
            .collect()
    }

    /// The picture as it is now, as one number (see `looked`): how much of it was read, what the gate makes of it and what the face shows.
    pub fn picture_stamp(&self) -> Option<u64> {
        use sha2::{Digest, Sha256};
        let visual = self.visual.as_ref()?;
        let mut hash = Sha256::new();
        hash.update(visual.covered.iter().filter(|c| **c).count().to_le_bytes());
        hash.update(self.factors().iter().sum::<f32>().to_le_bytes());
        hash.update(visual.expr.iter().sum::<f32>().to_le_bytes());
        Some(
            hash.finalize()
                .iter()
                .take(8)
                .fold(0u64, |acc, byte| acc << 8 | u64::from(*byte)),
        )
    }

    /// What the picture showed round each second (the stretch from [`SETUP`] before it to [`AFTER`] after): a second whose stretch is
    /// a blurred screen, a menu or a friend on the camera counts for less or nothing (see [`gate`]).
    pub fn factors(&self) -> Vec<f32> {
        match &self.visual {
            Some(visual) => gate::factors(visual, SETUP as usize, AFTER as usize),
            None => vec![1.0; self.seconds],
        }
    }

    /// The strength of every second, with the picture's say on it.
    fn gated(&self) -> Vec<f32> {
        let factors = self.factors();
        (0..self.seconds)
            .map(|second| self.strength(second) * factors.get(second).copied().unwrap_or(1.0))
            .collect()
    }

    /// What the picture shows of the stretch `from` to `to`, when it was read for it.
    pub fn gate(&self, from: usize, to: usize) -> Option<gate::Gate> {
        self.visual
            .as_ref()
            .and_then(|visual| gate::check(visual, from, to))
    }

    /// The strength of each second, kept for a moment: a payoff is a second or two long, and the second the sound peaks in is not
    /// always the one the crowd or the face did.
    pub fn strengths(&self) -> Vec<f32> {
        let raw = self.gated();
        (0..self.seconds)
            .map(|at| {
                raw[at.saturating_sub(1)..(at + 2).min(raw.len())]
                    .iter()
                    .copied()
                    .fold(0.0, f32::max)
            })
            .collect()
    }

    /// The best `count` windows of the part of the stream from `from` to `to`, best first, with their peaks at least [`SPACING`] apart.
    pub fn windows(&self, count: usize, from: f64, to: f64) -> Vec<Window> {
        let strengths = self.strengths();
        let raw = self.gated();
        let mut order: Vec<usize> = (0..self.seconds)
            .filter(|second| (*second as f64) >= from && (*second as f64) < to)
            .collect();
        order.sort_by(|a, b| {
            strengths[*b]
                .total_cmp(&strengths[*a])
                .then(raw[*b].total_cmp(&raw[*a]))
        });
        let mut peaks: Vec<usize> = Vec::new();
        for second in order {
            if peaks.len() == count || strengths[second] < 0.05 {
                break;
            }
            if peaks
                .iter()
                .all(|other| other.abs_diff(second) as f64 >= SPACING)
            {
                peaks.push(second);
            }
        }
        peaks
            .iter()
            .map(|peak| self.window_at(centre_of(&raw, *peak), strengths[*peak]))
            .collect()
    }

    /// The best `count` windows, a third of them chosen by the chat alone when there is a chat: a crowd answers things the sound does not
    /// show (a silent cutscene, a clip on screen), and the sound's windows would crowd them out.
    pub fn balanced(&self, count: usize, from: f64, to: f64) -> Vec<Window> {
        let Some(chat) = self.chat.as_ref().filter(|chat| chat.total > 200) else {
            return self.windows(count, from, to);
        };
        let by_chat = count / 3;
        let mut found = self.windows(count - by_chat, from, to);
        // The chat's own best seconds, each taken as the moment a few seconds before it.
        let mut order: Vec<usize> = (0..chat.seconds())
            .filter(|s| (*s as f64) >= from && (*s as f64) < to)
            .collect();
        order.sort_by(|a, b| chat.heat[*b].total_cmp(&chat.heat[*a]));
        let mut added = 0;
        let factors = self.factors();
        for second in order {
            if added == by_chat || chat.heat[second] < 0.1 {
                break;
            }
            let peak = second.saturating_sub(self.delay() as usize);
            let factor = factors.get(peak).copied().unwrap_or(1.0);
            if factor > 0.0
                && found
                    .iter()
                    .all(|w| (w.peak - peak as f64).abs() >= SPACING)
            {
                found.push(self.window_at(
                    peak,
                    self.strength(peak).max(chat.heat[second] * 0.9) * factor,
                ));
                added += 1;
            }
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        found
    }

    /// The window round a peak, with the reasons for it.
    pub fn window_at(&self, peak: usize, score: f32) -> Window {
        let duration = self.seconds as f64;
        let (start, end) = (
            (peak as f64 - SETUP).max(0.0),
            (peak as f64 + AFTER).min(duration),
        );
        let (kinds, reasons) = self.reasons(peak.saturating_sub(2), peak + 3);
        Window {
            peak: peak as f64,
            start,
            end,
            score,
            kinds,
            reasons,
        }
    }

    /// The signals that fire in the seconds `from` to `to` (the strongest value in them), strongest first, with the words for each.
    pub fn reasons(&self, from: usize, to: usize) -> (Vec<String>, Vec<String>) {
        let to = to.min(self.seconds);
        let mut found: Vec<(f32, &str, String)> = Vec::new();
        if from >= to {
            return (Vec::new(), Vec::new());
        }
        let top = |values: &[f32]| values[from..to].iter().copied().fold(0.0f32, f32::max);
        let at_top = |values: &[f32]| {
            (from..to)
                .max_by(|a, b| values[*a].total_cmp(&values[*b]))
                .unwrap_or(from)
        };
        let a = &self.audio;
        let scream = top(&a.scream);
        if scream >= 0.25 {
            let at = at_top(&a.scream);
            found.push((
                scream,
                "scream",
                format!(
                    "a shout: {:.0} dB above the usual level, up in the shouting range",
                    a.jump[at]
                ),
            ));
        }
        let laugh = top(&a.laugh);
        if laugh >= 0.25 {
            found.push((
                laugh,
                "laugh",
                "laughter-like: a loud sound pulsing at the rhythm of a laugh".to_string(),
            ));
        }
        let burst = top(&a.burst);
        if burst >= 0.25 {
            let at = at_top(&a.burst);
            found.push((
                burst,
                "burst",
                format!(
                    "quiet, then an explosion ({:.0} dB up out of near silence)",
                    a.level[at]
                        - a.level[at.saturating_sub(audio::BEFORE)..at]
                            .iter()
                            .copied()
                            .fold(f32::MAX, f32::min)
                ),
            ));
        }
        let loud = top(&a.loud);
        if loud >= 0.3 && scream < 0.25 {
            let at = at_top(&a.loud);
            found.push((
                loud * 0.8,
                "loud",
                format!(
                    "{:.0} dB louder than the usual level, rare for this stream",
                    a.jump[at]
                ),
            ));
        }
        if let Some(chat) = &self.chat {
            let delay = self.delay();
            let late = |second: usize| ((second as f64 + delay) as usize).min(chat.seconds());
            if let Some(text) = chat.describe(late(from), late(to)) {
                let heat = chat.heat[late(from).min(chat.seconds().saturating_sub(1))
                    ..late(to).max(late(from) + 1).min(chat.seconds())]
                    .iter()
                    .copied()
                    .fold(0.0f32, f32::max);
                found.push((heat.max(0.3), "chat", text));
            }
        }
        if let Some(visual) = &self.visual {
            if let Some((strength, text)) = visual.describe(from, to) {
                found.push((strength, "face", text));
            }
        }
        // What the picture shows of the stretch, when it is not what a clip needs.
        if let Some(gate) = self.gate(from, to) {
            for note in &gate.notes {
                found.push((0.05, "picture", format!("WARNING: {note}")));
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        (
            found
                .iter()
                .map(|(_, kind, _)| (*kind).to_string())
                .collect(),
            found.into_iter().map(|(_, _, text)| text).collect(),
        )
    }
}

/// A reaction that holds its strength for several seconds peaks in the middle of them, not at the first.
fn centre_of(raw: &[f32], near: usize) -> usize {
    let (from, to) = (near.saturating_sub(2), (near + 3).min(raw.len()));
    let top = raw[from..to].iter().copied().fold(0.0f32, f32::max);
    let tied: Vec<usize> = (from..to)
        .filter(|second| raw[*second] >= top * 0.98)
        .collect();
    tied[tied.len() / 2]
}

/// The windows' stretches joined where they touch, so that nothing is read or heard twice: `(start, end)`, in order.
pub fn merged(windows: &[Window], before: f64, after: f64, duration: f64) -> Vec<(f64, f64)> {
    let mut spans: Vec<(f64, f64)> = windows
        .iter()
        .map(|w| ((w.start - before).max(0.0), (w.end + after).min(duration)))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (start, end) in spans {
        match out.last_mut() {
            Some(last) if start <= last.1 + 1.0 => last.1 = last.1.max(end),
            _ => out.push((start, end)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet(seconds: usize) -> Signals {
        Signals {
            version: 1,
            seconds,
            audio: audio::Track {
                level: vec![-30.0; seconds],
                jump: vec![0.0; seconds],
                loud: vec![0.0; seconds],
                scream: vec![0.0; seconds],
                laugh: vec![0.0; seconds],
                burst: vec![0.0; seconds],
            },
            chat: None,
            visual: None,
            lag: None,
            looked: None,
            ..Default::default()
        }
    }

    #[test]
    fn of_a_long_stream_only_what_is_said_round_its_windows_is_written_down_and_a_video_that_is_mostly_windows_is_written_down_whole(
    ) {
        let shout = |signals: &mut Signals, second: usize| {
            signals.audio.scream[second] = 0.9;
            signals.audio.jump[second] = 14.0;
            signals.audio.loud[second] = 1.0;
        };
        // Four hours with five shouts: the regions round them, a few minutes in all.
        let mut long = quiet(14_400);
        for second in [600usize, 3000, 6000, 9000, 12_000] {
            shout(&mut long, second);
        }
        let regions = super::super::regions_to_hear(&long).expect("only the regions");
        assert_eq!(regions.len(), 5, "{regions:?}");
        assert!(
            regions.iter().all(|(from, to)| to - from < 120.0)
                && regions[0].0 < 600.0
                && regions[0].1 > 600.0,
            "{regions:?}"
        );
        assert!(super::super::regions::total_seconds(&regions) < 600.0);
        // Ten minutes with a shout every half a minute: nearly all of it is round a window, so it is written down whole.
        let mut dense = quiet(600);
        for second in (20..600).step_by(30) {
            shout(&mut dense, second);
        }
        assert_eq!(super::super::regions_to_hear(&dense), None);
        // A stream with no windows at all has nothing to leave out either.
        assert_eq!(super::super::regions_to_hear(&quiet(3000)), None);
    }

    #[test]
    fn a_stream_in_which_nobody_talks_is_said_in_its_own_words_and_other_problems_are_left_as_they_are(
    ) {
        use crate::problem::{Code, Problem};
        let said = Problem::of(&super::super::in_gaming_words(
            Problem::no_speech("No speech was found in this video.").into(),
        ));
        assert_eq!(said.code, Code::NoSpeech);
        assert!(
            said.message
                .contains("Nobody was heard talking in this stream")
                && said
                    .fix
                    .as_deref()
                    .is_some_and(|fix| fix.contains("streamer")),
            "{said:?}"
        );
        let other = Problem::of(&super::super::in_gaming_words(Problem::cancelled().into()));
        assert_eq!(other.code, Code::Cancelled);
    }

    #[test]
    fn windows_sit_on_the_peaks_with_the_setup_before_and_a_little_after_and_stay_apart() {
        let mut signals = quiet(600);
        for second in [100usize, 101, 102] {
            signals.audio.scream[second] = 0.9;
            signals.audio.jump[second] = 14.0;
            signals.audio.loud[second] = 1.0;
        }
        signals.audio.scream[120] = 0.8; // within 30 s of the first: the same moment
        signals.audio.scream[400] = 0.6;
        let windows = signals.windows(5, 0.0, 600.0);
        assert_eq!(windows.len(), 2, "{windows:?}");
        assert_eq!(windows[0].peak, 101.0);
        assert_eq!((windows[0].start, windows[0].end), (87.0, 106.0));
        assert_eq!(windows[1].peak, 400.0);
        assert_eq!(windows[0].kinds[0], "scream");
        assert!(windows[0].reasons[0].contains("shout"));
    }

    #[test]
    fn the_crowd_answers_late_so_a_chat_spike_points_at_the_seconds_before_it() {
        let mut signals = quiet(300);
        let mut chat = chat::Track {
            heat: vec![0.0; 300],
            messages: vec![10.0; 300],
            laugh: vec![5.0; 300],
            cheer: vec![0.0; 300],
            groan: vec![0.0; 300],
            speed: vec![3.0; 300],
            total: 3000,
        };
        chat.heat[154] = 1.0;
        signals.chat = Some(chat);
        // A stream whose chat is measured to answer 4 s late: the spike is at 154 s, the moment it answers is about 150.
        signals.lag = Some(lag::Lag {
            seconds: 4.0,
            ..lag::Lag::default()
        });
        let windows = signals.windows(1, 0.0, 300.0);
        assert!(
            (windows[0].peak - 150.0).abs() <= 1.0,
            "{}",
            windows[0].peak
        );
        assert_eq!(windows[0].kinds, ["chat"]);
    }

    #[test]
    fn a_third_of_the_balanced_windows_come_from_the_chat_each_a_delay_before_its_spike_and_apart_from_the_rest(
    ) {
        let mut signals = quiet(700);
        let mut chat = chat::Track {
            heat: vec![0.0; 700],
            messages: vec![10.0; 700],
            laugh: vec![5.0; 700],
            cheer: vec![0.0; 700],
            groan: vec![0.0; 700],
            speed: vec![3.0; 700],
            total: 3000,
        };
        // A shout, and three spikes of the chat (one of them 8 s after the shout's own moment: the same one).
        signals.audio.scream[100] = 0.9;
        signals.audio.jump[100] = 14.0;
        signals.audio.loud[100] = 1.0;
        for (second, heat) in [(154usize, 1.0f32), (350, 0.9), (520, 0.8), (108, 0.7)] {
            chat.heat[second] = heat;
        }
        signals.chat = Some(chat.clone());
        signals.lag = Some(lag::Lag {
            seconds: 4.0,
            ..lag::Lag::default()
        });
        let found = signals.balanced(6, 0.0, 700.0);
        let mut peaks: Vec<f64> = found.iter().map(|window| window.peak).collect();
        peaks.sort_by(f64::total_cmp);
        assert!(
            peaks.iter().any(|peak| (peak - 150.0).abs() <= 1.0),
            "the spike at 154 s is a moment at 150: {peaks:?}"
        );
        assert!(
            peaks.iter().any(|peak| (peak - 346.0).abs() <= 1.0)
                && peaks.iter().any(|peak| (peak - 516.0).abs() <= 1.0),
            "{peaks:?}"
        );
        assert!(
            peaks.windows(2).all(|pair| pair[1] - pair[0] >= SPACING),
            "no two windows on one moment: {peaks:?}"
        );
        // The spike next to the shout is not a window of its own.
        assert_eq!(peaks.len(), 4, "{peaks:?}");
        // A chat of 200 messages or fewer is not a crowd: the windows are the plain ones.
        chat.total = 150;
        signals.chat = Some(chat);
        assert_eq!(
            signals.balanced(6, 0.0, 700.0),
            signals.windows(6, 0.0, 700.0)
        );
    }

    #[test]
    fn a_stream_with_no_measured_delay_reads_the_chat_twelve_seconds_late() {
        let mut signals = quiet(300);
        let mut chat = chat::Track {
            heat: vec![0.0; 300],
            messages: vec![10.0; 300],
            laugh: vec![0.0; 300],
            cheer: vec![0.0; 300],
            groan: vec![0.0; 300],
            speed: vec![3.0; 300],
            total: 3000,
        };
        chat.heat[162] = 1.0;
        signals.chat = Some(chat);
        assert_eq!(signals.delay(), 12.0);
        let windows = signals.windows(1, 0.0, 300.0);
        assert!(
            (windows[0].peak - 150.0).abs() <= 1.0,
            "{}",
            windows[0].peak
        );
    }

    #[test]
    fn sound_and_chat_together_beat_either_alone() {
        let mut signals = quiet(300);
        signals.audio.scream[50] = 0.7;
        signals.audio.jump[50] = 10.0;
        signals.audio.scream[200] = 0.7;
        signals.audio.jump[200] = 10.0;
        let mut chat = chat::Track {
            heat: vec![0.0; 300],
            messages: vec![10.0; 300],
            laugh: vec![0.0; 300],
            cheer: vec![0.0; 300],
            groan: vec![0.0; 300],
            speed: vec![1.0; 300],
            total: 3000,
        };
        chat.heat[204] = 0.8;
        signals.chat = Some(chat);
        signals.lag = Some(lag::Lag {
            seconds: 4.0,
            ..lag::Lag::default()
        });
        let windows = signals.windows(2, 0.0, 300.0);
        assert_eq!(windows[0].peak as usize, 200);
    }

    #[test]
    fn overlapping_windows_are_joined_for_reading() {
        let signals = quiet(1000);
        let windows = [
            signals.window_at(100, 1.0),
            signals.window_at(120, 1.0),
            signals.window_at(500, 1.0),
        ];
        let spans = merged(&windows, 30.0, 10.0, 1000.0);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0], (56.0, 135.0));
    }
}
