//! Whisper, run on this Mac by the whisper.cpp program (`whisper-cli`).

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;

use super::models::ModelSpec;
use super::{longest_word, ms, Request, SpeechModel, Word};
use crate::paths;
use crate::process::{find_binary, run, run_streaming_stderr};

/// Whisper writes in the style of the text it is shown first. Shown this, it
/// keeps full stops, commas and capitals; shown nothing, it often drops them.
const ENGLISH_STYLE: &str = "Hello. This is a conversation, written with full punctuation and capital letters.";
/// Whisper measures time in steps this long.
const CLOCK_TICK: f64 = 0.02;
const TIMEOUT: Duration = Duration::from_secs(6 * 3600);

pub struct WhisperCpp {
    pub spec: &'static ModelSpec,
}

impl SpeechModel for WhisperCpp {
    fn id(&self) -> &str {
        self.spec.id
    }

    fn language(&self, audio: &Path) -> Result<String> {
        let mut command = self.command(audio)?;
        command.args(["--language", "auto", "--detect-language"]);
        let out = run(&mut command, None, Duration::from_secs(300))?;
        parse_detected(&out.stderr).ok_or_else(|| anyhow!("Whisper could not tell which language is spoken: {}", out.last_error_line()))
    }

    fn words(&self, audio: &Path, request: &Request, on_progress: &mut dyn FnMut(f64)) -> Result<Vec<Word>> {
        paths::in_scratch_dir("speech", |workdir| self.words_in(audio, request, workdir, on_progress))
    }
}

impl WhisperCpp {
    fn command(&self, audio: &Path) -> Result<Command> {
        if !self.spec.installed() {
            bail!("The speech model \"{}\" is not downloaded yet.", self.spec.label);
        }
        let program = find_binary("whisper-cli").ok_or_else(|| anyhow!("The speech program (whisper-cli) is not installed."))?;
        let mut command = Command::new(program);
        command.arg("--model").arg(self.spec.path()).arg("--file").arg(audio);
        Ok(command)
    }

    fn words_in(&self, audio: &Path, request: &Request, workdir: &Path, on_progress: &mut dyn FnMut(f64)) -> Result<Vec<Word>> {
        let output = workdir.join("words");
        let mut command = self.command(audio)?;
        command.args(["--language", request.language]);
        // One word per line of output, with everything known about it.
        command.args(["--max-len", "1", "--split-on-word", "--output-json-full", "--output-file"]).arg(&output);
        // Exact word timings. They only work with this faster mode switched off.
        command.args(["--dtw", self.spec.timing_preset, "--no-flash-attn"]);
        if request.language == "en" {
            command.args(["--prompt", ENGLISH_STYLE]);
        }
        if let Some((start, end)) = request.range {
            let milliseconds = |seconds: f64| ((seconds * 1000.0).round() as u64).to_string();
            command.args(["--offset-t", &milliseconds(start), "--duration", &milliseconds(end - start)]);
        }

        // Progress comes on stderr, without the chatter that normally goes with
        // it. Stdout repeats every word several times over and is not needed:
        // the words are read from the file.
        command.args(["--print-progress", "--no-prints"]);
        let out = run_streaming_stderr(&mut command, TIMEOUT, |line| {
            if let Some(done) = parse_progress(line) {
                on_progress(done);
            }
        })?;
        if !out.success {
            bail!("Whisper stopped: {}", out.last_error_line());
        }
        let json = std::fs::read_to_string(output.with_extension("json")).context("Whisper finished without writing the words")?;
        let (start, end) = request.range.unwrap_or((0.0, f64::INFINITY));
        let mut words = parse_words(&json, start)?;
        // Whisper works in fixed windows and can run a little past the end asked
        // for. What it hears there is pinned to the last tick of its clock.
        words.retain(|word| word.end < end - CLOCK_TICK);
        Ok(words)
    }
}

#[derive(Deserialize)]
struct Output {
    transcription: Vec<Segment>,
}

#[derive(Deserialize)]
struct Segment {
    text: String,
    offsets: Offsets,
    tokens: Vec<Token>,
}

#[derive(Deserialize)]
struct Offsets {
    to: i64,
}

/// Whisper writes in pieces smaller than a word: "You" + "'ve", "work" + ",".
#[derive(Deserialize)]
struct Token {
    text: String,
    /// The chance, 0 to 1, that this piece is right.
    p: f32,
    /// When the piece ends, in hundredths of a second; -1 when not known.
    #[serde(default = "unknown")]
    t_dtw: i64,
}

fn unknown() -> i64 {
    -1
}

/// Reads the words out of whisper-cli's full JSON, made with one word per
/// segment. `from` is where the transcribed stretch begins.
///
/// Whisper says exactly when each piece of a word ends, not when it begins. So
/// a word begins when the word before it (and its punctuation) is over, unless
/// that would make it longer than it could take to say.
///
/// When Whisper writes words it cannot find in the sound, it gives every
/// piece of them the same time. Those are passed on as they are; the caller
/// knows them by it.
pub fn parse_words(json: &str, from: f64) -> Result<Vec<Word>> {
    let output: Output = serde_json::from_str(json).context("Whisper wrote words that could not be read")?;
    let mut words: Vec<Word> = Vec::new();
    let mut free_from = from;
    for segment in &output.transcription {
        let text = segment.text.trim();
        // Markers such as [_BEG_] are bookkeeping, and [BLANK_AUDIO] is not a word.
        if text.is_empty() || (text.starts_with('[') && text.ends_with(']')) {
            continue;
        }
        let tokens: Vec<&Token> = segment.tokens.iter().filter(|token| !token.text.starts_with("[_")).collect();
        let spoken: Vec<&Token> = tokens.iter().copied().filter(|token| token.text.chars().any(char::is_alphanumeric)).collect();
        let ends = |token: &Token| if token.t_dtw >= 0 { token.t_dtw as f64 / 100.0 } else { segment.offsets.to as f64 / 1000.0 };
        let (Some(last), Some(last_spoken)) = (tokens.last(), spoken.last()) else {
            // Punctuation on its own belongs to the word before it.
            if let Some(previous) = words.last_mut() {
                previous.text.push_str(text);
            }
            continue;
        };
        let end = ends(last_spoken).max(free_from);
        words.push(Word {
            text: text.to_string(),
            start: ms(free_from.max(end - longest_word(text))),
            end: ms(end),
            confidence: spoken.iter().map(|token| token.p).fold(1.0, f32::min),
        });
        free_from = ends(last).max(end);
    }
    Ok(words)
}

/// "whisper_print_progress_callback: progress =  22%" -> 0.22
fn parse_progress(line: &str) -> Option<f64> {
    let (_, rest) = line.split_once("progress =")?;
    Some(rest.trim().strip_suffix('%')?.parse::<f64>().ok()? / 100.0)
}

/// "whisper_full_with_state: auto-detected language: en (p = 0.999883)" -> "en"
fn parse_detected(stderr: &str) -> Option<String> {
    let (_, rest) = stderr.split_once("auto-detected language: ")?;
    let code: String = rest.chars().take_while(|letter| letter.is_ascii_alphabetic()).collect();
    (!code.is_empty()).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One segment the way whisper-cli writes it: (piece, chance, end in hundredths).
    fn segment(text: &str, to: i64, tokens: &[(&str, f32, i64)]) -> String {
        let tokens: Vec<String> = tokens.iter().map(|(text, p, t_dtw)| format!(r#"{{"text":"{text}","p":{p},"t_dtw":{t_dtw}}}"#)).collect();
        format!(r#"{{"text":"{text}","offsets":{{"from":0,"to":{to}}},"tokens":[{}]}}"#, tokens.join(","))
    }

    fn output(segments: &[String]) -> String {
        format!(r#"{{"result":{{"language":"en"}},"transcription":[{}]}}"#, segments.join(","))
    }

    #[test]
    fn a_word_starts_when_the_one_before_it_is_over() {
        let json = output(&[
            segment("", 0, &[("[_BEG_]", 0.8, -1)]),
            segment(" You've", 1100, &[(" You", 0.5, 292), ("'ve", 0.82, 326)]),
            segment(" said", 2210, &[(" said", 0.99, 354)]),
            segment(" work,", 7860, &[(" work", 0.99, 384), (",", 0.58, 408)]),
            segment(" in", 9000, &[(" in", 0.97, 420), ("[_TT_420]", 0.1, -1)]),
        ]);
        let words = parse_words(&json, 0.0).unwrap();
        let read: Vec<(&str, f64, f64)> = words.iter().map(|word| (word.text.as_str(), word.start, word.end)).collect();
        // "You've" follows a silence, so it gets the longest a five-letter word can take.
        assert_eq!(read, [("You've", 2.66, 3.26), ("said", 3.26, 3.54), ("work,", 3.54, 3.84), ("in", 4.08, 4.2)]);
        // The comma's own doubt does not make "work," doubtful; the weakest spoken piece counts.
        assert_eq!(words.iter().map(|word| word.confidence).collect::<Vec<_>>(), [0.5, 0.99, 0.99, 0.97]);
    }

    #[test]
    fn stray_punctuation_joins_the_word_before_and_noise_labels_are_dropped() {
        let json = output(&[
            segment(" Wait", 500, &[(" Wait", 0.9, 50)]),
            segment(" ...", 900, &[(" ...", 0.9, 90)]),
            segment(" [BLANK_AUDIO]", 3000, &[(" [", 0.9, 100), ("BLANK", 0.9, 200), ("_AUDIO", 0.9, 250), ("]", 0.9, 300)]),
        ]);
        let words = parse_words(&json, 0.0).unwrap();
        assert_eq!(words.len(), 1);
        assert_eq!(words[0].text, "Wait...");
    }

    #[test]
    fn falls_back_to_the_rough_time_when_the_exact_one_is_missing() {
        let json = output(&[segment(" hi", 61250, &[(" hi", 0.9, -1)])]);
        let words = parse_words(&json, 60.0).unwrap();
        assert_eq!((words[0].start, words[0].end), (60.83, 61.25));
        // A stretch never produces a word from before it began.
        let early = parse_words(&output(&[segment(" hi", 60100, &[(" hi", 0.9, 6010)])]), 60.0).unwrap();
        assert_eq!((early[0].start, early[0].end), (60.0, 60.1));
    }

    #[test]
    fn reads_how_far_whisper_has_got() {
        assert_eq!(parse_progress("whisper_print_progress_callback: progress =  22%"), Some(0.22));
        assert_eq!(parse_progress("whisper_print_progress_callback: progress = 100%"), Some(1.0));
        assert_eq!(parse_progress("[00:01:21.170 --> 00:01:21.400]   don't"), None);
    }

    #[test]
    fn reads_the_detected_language() {
        assert_eq!(parse_detected("x\nwhisper_full_with_state: auto-detected language: hi (p = 0.91)\n"), Some("hi".into()));
        assert_eq!(parse_detected("error: failed to open audio"), None);
    }
}
