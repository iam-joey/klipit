//! Whisper, run on this Mac by the whisper.cpp program (`whisper-cli`).

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use serde::Deserialize;

use super::hindi;
use super::models::ModelSpec;
use super::{longest_word, ms, plain, Heard, SpeechModel, Word};
use crate::paths;
use crate::problem::{Code, Problem};
use crate::process::{run, run_streaming_stderr};
use crate::tools;

/// Whisper writes in the style of the text it is shown first. Shown this, it
/// keeps full stops, commas and capitals, which shown nothing it often drops;
/// and it writes "um" and "uh", which left alone it drops and which can then
/// not be cut. Measured with large-v3-turbo: OpenAI's own sentence for this
/// ("Umm, let me think like, hmm...") kept none of them here.
pub(super) const ENGLISH_STYLE: &str =
    "Hello. Um, this is a conversation, uh, written with, um, full punctuation and, uh, capital letters.";
/// This many words in a row in the hint's own order are an echo of it. Three
/// could be someone really saying "this is a".
const ECHO_WORDS: usize = 4;
const PROGRAM: &str = "whisper-cli";
const TIMEOUT: Duration = Duration::from_secs(6 * 3600);

pub struct WhisperCpp {
    pub spec: &'static ModelSpec,
}

impl SpeechModel for WhisperCpp {
    fn id(&self) -> &str {
        self.spec.id
    }

    fn ready(&self) -> Result<()> {
        self.command(Path::new("")).map(|_| ())
    }

    fn hear(
        &self,
        audio: &Path,
        language: Option<&str>,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Heard> {
        let language = match language {
            Some(language) => language.to_string(),
            None => self.language(audio)?,
        };
        let words = paths::in_scratch_dir("speech", |workdir| {
            self.words_in(audio, &language, workdir, on_progress)
        })?;
        Ok(Heard { language, words })
    }
}

impl WhisperCpp {
    /// The language spoken in `audio`, as a two-letter code. Whisper only listens to half a minute when asked, and a start with
    /// music or an English greeting says little of a Hinglish talk, so a long recording is listened to at three places and the
    /// language most of them found is the answer.
    fn language(&self, audio: &Path) -> Result<String> {
        let seconds = crate::intake::media::probe(audio).map_or(0.0, |probe| probe.duration);
        let mut votes = Vec::new();
        let mut failure = None;
        for (start, length) in hindi::listening_windows(seconds) {
            match self.language_in(audio, start, length) {
                Ok(code) => votes.push(code),
                Err(error) => failure = Some(error),
            }
        }
        match (hindi::pick_language(&votes), failure) {
            (Some(code), _) => Ok(code),
            (None, Some(error)) => Err(error),
            (None, None) => Err(Problem::new(Code::Unexpected, "Whisper could not tell which language is spoken.")
                .fix("Choose the language yourself and try again.")
                .into()),
        }
    }

    /// What Whisper makes of the language of the `length` seconds of `audio` from `start`.
    fn language_in(&self, audio: &Path, start: f64, length: f64) -> Result<String> {
        let mut command = self.command(audio)?;
        command.args(["--language", "auto", "--detect-language"]);
        command.args(["--offset-t", &format!("{}", (start * 1000.0) as u64)]);
        command.args(["--duration", &format!("{}", (length * 1000.0) as u64)]);
        let out = run(&mut command, None, Duration::from_secs(300))?;
        parse_detected(&out.stderr).ok_or_else(|| {
            Problem::new(
                Code::Unexpected,
                "Whisper could not tell which language is spoken.",
            )
            .fix("Choose the language yourself and try again.")
            .detail(out.last_error_line())
            .into()
        })
    }

    fn command(&self, audio: &Path) -> Result<Command> {
        if !self.spec.installed() {
            return Err(Problem::not_downloaded(self.spec.label, self.spec.id).into());
        }
        let program = tools::find(PROGRAM).ok_or_else(|| {
            Problem::not_installed(&format!("The speech program ({PROGRAM})"), PROGRAM)
        })?;
        let mut command = Command::new(program);
        command
            .arg("--model")
            .arg(self.spec.path())
            .arg("--file")
            .arg(audio);
        Ok(command)
    }

    fn words_in(
        &self,
        audio: &Path,
        language: &str,
        workdir: &Path,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Vec<Word>> {
        let output = workdir.join("words");
        let mut command = self.command(audio)?;
        command.args(["--language", language]);
        // One word per line of output, with everything known about it.
        command
            .args([
                "--max-len",
                "1",
                "--split-on-word",
                "--output-json-full",
                "--output-file",
            ])
            .arg(&output);
        // Exact word timings. They only work with this faster mode switched off.
        command.args(["--dtw", self.spec.timing_preset, "--no-flash-attn"]);
        if language == "en" {
            command.args(["--prompt", ENGLISH_STYLE]);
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
            return Err(stopped().detail(out.last_error_line()).into());
        }
        let json = std::fs::read(output.with_extension("json"))
            .map_err(|_| stopped().detail("it finished without writing the words"))?;
        let words = parse_words(&readable(&json))?;
        Ok(if language == "en" {
            without_echo(words, ENGLISH_STYLE)
        } else {
            words
        })
    }
}

/// The text of Whisper's file. Where a stretch of speech runs out in the middle of a Hindi letter, Whisper writes the first
/// bytes of that letter and no more, which is not text; the half letter is dropped, as nothing can be made of it, instead of
/// the whole file being refused (a recording of ten minutes of Hindi has several).
fn readable(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\u{FFFD}', "")
}

/// Removes the style hint where Whisper wrote it back as if it had been said,
/// which it sometimes does over sound with no speech in it. It may or may not
/// write the hint's "um"s back, so they count for neither side.
pub(super) fn without_echo(words: Vec<Word>, hint: &str) -> Vec<Word> {
    let told = |word: &String| word != "um" && word != "uh";
    let hint: Vec<String> = hint.split_whitespace().map(plain).filter(told).collect();
    let (places, said): (Vec<usize>, Vec<String>) = words.iter().map(|word| plain(&word.text)).enumerate().filter(|(_, word)| told(word)).unzip();
    let mut echoed = vec![false; words.len()];
    let mut at = 0;
    while at < said.len() {
        // The longest run from here that follows the hint's own order, from anywhere in it.
        let run = (0..hint.len())
            .map(|from| {
                said[at..]
                    .iter()
                    .zip(&hint[from..])
                    .take_while(|(said, hinted)| said == hinted)
                    .count()
            })
            .max()
            .unwrap_or(0);
        if run >= ECHO_WORDS {
            echoed[places[at]..=places[at + run - 1]].fill(true);
        }
        at += run.max(1);
    }
    words
        .into_iter()
        .zip(echoed)
        .filter(|(_, echoed)| !echoed)
        .map(|(word, _)| word)
        .collect()
}

/// Whisper ran and did not produce a transcript.
fn stopped() -> Problem {
    Problem::new(Code::Unexpected, "Whisper stopped before it finished.")
        .fix("Try again. If it keeps happening, remove the speech model and download it again.")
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
/// segment.
///
/// Whisper says exactly when each piece of a word ends, not when it begins. So
/// a word begins when the word before it (and its punctuation) is over, unless
/// that would make it longer than it could take to say.
///
/// When Whisper writes words it cannot find in the sound, it gives every
/// piece of them the same time. Those are passed on as they are; the caller
/// knows them by it.
pub fn parse_words(json: &str) -> Result<Vec<Word>> {
    let output: Output = serde_json::from_str(json)
        .map_err(|error| stopped().detail(format!("its words could not be read: {error}")))?;
    let mut words: Vec<Word> = Vec::new();
    let mut free_from = 0.0;
    for segment in &output.transcription {
        let text = segment.text.trim();
        // Markers such as [_BEG_] are bookkeeping, and [BLANK_AUDIO] is not a word.
        if text.is_empty() || (text.starts_with('[') && text.ends_with(']')) {
            continue;
        }
        let tokens: Vec<&Token> = segment
            .tokens
            .iter()
            .filter(|token| !token.text.starts_with("[_"))
            .collect();
        let spoken: Vec<&Token> = tokens
            .iter()
            .copied()
            .filter(|token| token.text.chars().any(char::is_alphanumeric))
            .collect();
        let ends = |token: &Token| {
            if token.t_dtw >= 0 {
                token.t_dtw as f64 / 100.0
            } else {
                segment.offsets.to as f64 / 1000.0
            }
        };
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
    let code: String = rest
        .chars()
        .take_while(|letter| letter.is_ascii_alphabetic())
        .collect();
    (!code.is_empty()).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One segment the way whisper-cli writes it: (piece, chance, end in hundredths).
    fn segment(text: &str, to: i64, tokens: &[(&str, f32, i64)]) -> String {
        let tokens: Vec<String> = tokens
            .iter()
            .map(|(text, p, t_dtw)| format!(r#"{{"text":"{text}","p":{p},"t_dtw":{t_dtw}}}"#))
            .collect();
        format!(
            r#"{{"text":"{text}","offsets":{{"from":0,"to":{to}}},"tokens":[{}]}}"#,
            tokens.join(",")
        )
    }

    fn output(segments: &[String]) -> String {
        format!(
            r#"{{"result":{{"language":"en"}},"transcription":[{}]}}"#,
            segments.join(",")
        )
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
        let words = parse_words(&json).unwrap();
        let read: Vec<(&str, f64, f64)> = words
            .iter()
            .map(|word| (word.text.as_str(), word.start, word.end))
            .collect();
        // "You've" follows a silence, so it gets the longest a five-letter word can take.
        assert_eq!(
            read,
            [
                ("You've", 2.66, 3.26),
                ("said", 3.26, 3.54),
                ("work,", 3.54, 3.84),
                ("in", 4.08, 4.2)
            ]
        );
        // The comma's own doubt does not make "work," doubtful; the weakest spoken piece counts.
        assert_eq!(
            words.iter().map(|word| word.confidence).collect::<Vec<_>>(),
            [0.5, 0.99, 0.99, 0.97]
        );
    }

    #[test]
    fn half_a_hindi_letter_at_the_end_of_a_stretch_is_dropped_and_the_rest_is_read() {
        // "\u{92e}\u{947}\u{902}" is मेंं; the next piece is the first two bytes of a letter, cut off.
        let mut json = output(&[
            segment(" \u{92e}\u{947}\u{902}", 1000, &[(" \u{92e}", 0.9, 90), ("\u{947}", 0.9, 95), ("\u{902}", 0.9, 100)]),
            segment(" X", 1000, &[(" X", 0.9, 101)]),
            segment(" visit", 1500, &[(" visit", 0.9, 150)]),
        ])
        .into_bytes();
        let at = json.windows(2).position(|pair| pair == b" X").unwrap() + 1;
        json.splice(at..at + 1, [0xE0, 0xA4]);
        assert!(String::from_utf8(json.clone()).is_err());
        let words = parse_words(&readable(&json)).unwrap();
        assert_eq!(
            words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>(),
            ["\u{92e}\u{947}\u{902}", "visit"]
        );
    }

    #[test]
    fn stray_punctuation_joins_the_word_before_and_noise_labels_are_dropped() {
        let json = output(&[
            segment(" Wait", 500, &[(" Wait", 0.9, 50)]),
            segment(" ...", 900, &[(" ...", 0.9, 90)]),
            segment(
                " [BLANK_AUDIO]",
                3000,
                &[
                    (" [", 0.9, 100),
                    ("BLANK", 0.9, 200),
                    ("_AUDIO", 0.9, 250),
                    ("]", 0.9, 300),
                ],
            ),
        ]);
        let words = parse_words(&json).unwrap();
        assert_eq!(words.len(), 1);
        assert_eq!(words[0].text, "Wait...");
    }

    #[test]
    fn falls_back_to_the_rough_time_when_the_exact_one_is_missing() {
        let json = output(&[segment(" hi", 61250, &[(" hi", 0.9, -1)])]);
        let words = parse_words(&json).unwrap();
        assert_eq!((words[0].start, words[0].end), (60.83, 61.25));
        // No word starts before the sound does.
        let early = parse_words(&output(&[segment(" hi", 100, &[(" hi", 0.9, 10)])])).unwrap();
        assert_eq!((early[0].start, early[0].end), (0.0, 0.1));
    }

    #[test]
    fn the_style_hint_written_back_as_speech_is_removed() {
        let said = |text: &str| -> Vec<Word> {
            text.split_whitespace()
                .map(|word| Word {
                    text: word.into(),
                    start: 0.0,
                    end: 0.0,
                    confidence: 0.9,
                })
                .collect()
        };
        let kept = |text: &str| {
            without_echo(said(text), ENGLISH_STYLE)
                .iter()
                .map(|word| word.text.clone())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(
            kept("This is a conversation, written with full punctuation and capital letters."),
            ""
        );
        assert_eq!(
            kept("Thank you. This is a conversation, and this is a conversation. Okay so"),
            "Thank you. and Okay so"
        );
        // With the hint's "um"s written back too.
        assert_eq!(kept("Hello. Um, this is a conversation, uh, written with, um, full punctuation. Bye"), "Bye");
        // Someone really saying the first few words of it is left alone.
        assert_eq!(
            kept("Look, this is a big deal, with full support."),
            "Look, this is a big deal, with full support."
        );
    }

    #[test]
    fn reads_how_far_whisper_has_got() {
        assert_eq!(
            parse_progress("whisper_print_progress_callback: progress =  22%"),
            Some(0.22)
        );
        assert_eq!(
            parse_progress("whisper_print_progress_callback: progress = 100%"),
            Some(1.0)
        );
        assert_eq!(
            parse_progress("[00:01:21.170 --> 00:01:21.400]   don't"),
            None
        );
    }

    #[test]
    fn reads_the_detected_language() {
        assert_eq!(
            parse_detected("x\nwhisper_full_with_state: auto-detected language: hi (p = 0.91)\n"),
            Some("hi".into())
        );
        assert_eq!(parse_detected("error: failed to open audio"), None);
    }
}
