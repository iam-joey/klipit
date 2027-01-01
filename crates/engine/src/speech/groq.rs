//! Groq: Whisper in the cloud, much cheaper and faster than the other speech service, used with the user's own key.
//!
//! The sound is cut at quiet moments into pieces that are sent side by side, and the words are put back on the video's clock.
//! Groq does not keep Hindi and English apart the way Deepgram's `multi` does, so with a Deepgram key saved as well, speech
//! that is Hindi or Hinglish goes to Deepgram (the engine finds that out, see [`super::hindi`]), and so does a piece that Groq
//! cannot take just now.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;

use super::deepgram::Deepgram;
use super::whisper_cpp::{ENGLISH_STYLE, ECHO_WORDS};
use super::services::{self, ServiceSpec};
use super::{hindi, ms, plain, speakers, Heard, SpeechModel, Word};
use crate::intake::media;
use crate::model::prices::{self, SpeechUsage};
use crate::problem::{Code, Problem};
use crate::paths;

const ADDRESS: &str = "https://api.groq.com/openai/v1";
const MODEL: &str = "whisper-large-v3-turbo";
/// A piece is about this long: about 3.6 MB as it is sent, well under Groq's 25 MB, and few enough requests for a long video.
const PIECE_SECONDS: f64 = 900.0;
/// How many pieces are being sent at the same time.
const AT_ONCE: usize = 6;
/// A piece is heard with this many seconds of its neighbours either side, so that a word on a cut is heard whole by one of them.
const PAD: f64 = 4.0;
/// A cut is moved to the quietest moment this close to where it would fall.
const QUIET_WITHIN: f64 = 20.0;
/// A last piece shorter than this is left on the one before it.
const LEAST_TAIL: f64 = 60.0;
/// Whisper's prompt holds 224 tokens: this many letters of names stay well under.
const PROMPT_LETTERS: usize = 500;
/// Whisper saying its prompt back gives the words no room: less than this many seconds each. People talk at a third of a
/// second a word, and the fastest at a sixth.
const ECHO_PACE: f64 = 0.1;
/// How many times a piece is sent in all.
const TRIES: usize = 3;
/// The longest pause Groq's `retry-after` is obeyed for, with another service to turn to and without one.
const PAUSE_WITH_ANOTHER: u64 = 20;
const PAUSE_ALONE: u64 = 90;
/// A stretch Whisper says is probably not speech, and is very unsure of, is something it made up.
const NO_SPEECH: f64 = 0.8;
const MADE_UP_LOGPROB: f64 = -1.0;

pub struct Groq {
    spec: &'static ServiceSpec,
    address: String,
    model: String,
    piece_seconds: f64,
    at_once: usize,
    terms: Mutex<Vec<String>>,
    used: Mutex<Vec<SpeechUsage>>,
    /// Deepgram, when its key is saved: Hindi goes to it, and a piece Groq cannot take.
    other: Option<Deepgram>,
}

/// A part of the sound sent as one request: what is heard (`from` to `until`) and which words of it are kept.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    from: f64,
    until: f64,
    keep_from: f64,
    keep_until: f64,
}

/// The pieces that cover `duration` seconds. `quiet` moves a cut, given where it would fall and how far it may move.
fn plan(duration: f64, piece: f64, quiet: &mut dyn FnMut(f64, f64) -> f64) -> Vec<Piece> {
    let (pad, within, least) = (PAD.min(piece / 10.0), QUIET_WITHIN.min(piece / 10.0), LEAST_TAIL.min(piece / 4.0));
    let mut cuts = vec![0.0];
    let mut at = piece;
    while duration - at > least {
        let cut = ms(quiet(at, within));
        cuts.push(cut);
        at = cut + piece;
    }
    cuts.iter()
        .enumerate()
        .map(|(index, &start)| {
            let end = cuts.get(index + 1).copied();
            Piece {
                from: (start - pad).max(0.0),
                until: end.map_or(duration, |end| (end + pad).min(duration)),
                keep_from: start,
                keep_until: end.unwrap_or(f64::MAX),
            }
        })
        .collect()
}

/// The quietest moment within `within` seconds of `at`; `at` itself when the sound cannot be read.
fn quietest_near(audio: &Path, at: f64, within: f64) -> f64 {
    const RATE: u32 = 8000;
    let from = (at - within).max(0.0);
    let Ok(samples) = media::decode_mono(audio, from, 2.0 * within, RATE) else {
        return at;
    };
    // The loudness of each tenth of a second; the quietest four in a row.
    let tenths: Vec<f32> = samples.chunks(RATE as usize / 10).map(|chunk| chunk.iter().map(|sample| sample * sample).sum::<f32>() / chunk.len() as f32).collect();
    tenths
        .windows(4)
        .map(|window| window.iter().sum::<f32>())
        .enumerate()
        // Of equally quiet moments, the one nearest where the cut would fall.
        .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| (from + a.0 as f64 / 10.0 + 0.2 - at).abs().total_cmp(&(from + b.0 as f64 / 10.0 + 0.2 - at).abs())))
        .map_or(at, |(index, _)| from + index as f64 / 10.0 + 0.2)
}

impl Groq {
    pub fn connect(spec: &'static ServiceSpec) -> Box<dyn SpeechModel> {
        let other = services::find("deepgram").filter(|deepgram| deepgram.key().is_some()).map(Deepgram::new);
        Box::new(Self {
            model: std::env::var("CLIPKIT_GROQ_MODEL").ok().filter(|model| !model.trim().is_empty()).unwrap_or_else(|| MODEL.to_string()),
            piece_seconds: std::env::var("CLIPKIT_GROQ_PIECE_SECONDS").ok().and_then(|text| text.parse().ok()).filter(|seconds| *seconds >= 30.0).unwrap_or(PIECE_SECONDS),
            ..Self::at(spec, crate::model::http::base_url("CLIPKIT_GROQ_BASE_URL", ADDRESS), other)
        })
    }

    fn at(spec: &'static ServiceSpec, address: String, other: Option<Deepgram>) -> Self {
        Self {
            spec,
            address,
            model: MODEL.to_string(),
            piece_seconds: PIECE_SECONDS,
            at_once: AT_ONCE,
            terms: Mutex::new(Vec::new()),
            used: Mutex::new(Vec::new()),
            other,
        }
    }

    /// What Whisper is given so that it spells the video's names and punctuates, and, for `english` speech, keeps the
    /// fillers. The style comes last: it is what the words after it follow.
    fn prompt(&self, english: bool) -> Option<String> {
        let terms = self.terms.lock().map(|terms| terms.clone()).unwrap_or_default();
        if terms.is_empty() {
            return english.then(|| ENGLISH_STYLE.to_string());
        }
        let mut prompt = String::from("Hello, and welcome. Today we talk about");
        for term in terms {
            let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
            if prompt.len() + term.len() > PROMPT_LETTERS {
                break;
            }
            prompt.push_str(&format!(" {term},"));
        }
        prompt.push_str(" and more.");
        if english {
            prompt.push(' ');
            prompt.push_str(ENGLISH_STYLE);
        }
        Some(prompt)
    }

    /// Sends one small sound file and returns Groq's reply as it came. A refusal that can pass is tried again.
    fn send(&self, key: &str, file: &Path, language: Option<&str>, english: bool) -> Result<String> {
        let (label, id) = (self.spec.label, self.spec.id);
        let mut fields = vec![
            ("model", self.model.as_str()),
            ("response_format", "verbose_json"),
            ("timestamp_granularities[]", "word"),
            ("timestamp_granularities[]", "segment"),
            ("temperature", "0"),
        ];
        if let Some(language) = language {
            fields.push(("language", language));
        }
        let prompt = self.prompt(english);
        if let Some(prompt) = &prompt {
            fields.push(("prompt", prompt));
        }
        let audio = std::fs::read(file)?;
        let boundary = format!("clipkit{:032x}", SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos()));
        let body = multipart(&boundary, &fields, media::UPLOAD_FILE, media::UPLOAD_TYPE, &audio);
        let longest_pause = if self.other.is_some() { PAUSE_WITH_ANOTHER } else { PAUSE_ALONE };
        let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(30)).timeout(Duration::from_secs(300)).build();
        let mut attempt = 0;
        loop {
            attempt += 1;
            let began = std::time::Instant::now();
            let response = agent
                .post(&format!("{}/audio/transcriptions", self.address))
                .set("Authorization", &format!("Bearer {key}"))
                .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
                .send_bytes(&body);
            let host = crate::logging::host_of(&self.address);
            match response {
                Ok(response) => {
                    tracing::info!(host, audio_bytes = audio.len(), secs = crate::logging::secs(began.elapsed()), "speech service answered");
                    return response.into_string().map_err(|error| Problem::bad_reply(label, id).detail(error.to_string()).into());
                }
                Err(ureq::Error::Status(status, response)) => {
                    let asked = response.header("retry-after").and_then(|text| text.trim().parse::<f64>().ok()).map(|seconds| seconds.max(0.0));
                    // On a server the service's own words are neither logged nor passed on.
                    let said = response.into_json::<Value>().ok().and_then(|body| body["error"]["message"].as_str().map(str::to_owned)).filter(|_| !crate::mode::on_a_server());
                    tracing::warn!(host, status, attempt, said = said.as_deref().unwrap_or_default(), "speech service request refused");
                    // 498 is Groq's own "no room just now".
                    let passes = matches!(status, 429 | 498 | 500..=599);
                    if passes && attempt < TRIES && asked.is_none_or(|seconds| seconds <= longest_pause as f64) {
                        std::thread::sleep(asked.map_or_else(|| backoff(attempt), Duration::from_secs_f64));
                        continue;
                    }
                    let problem = if status == 498 { Problem::busy(label, id) } else { Problem::from_http(label, id, status, said) };
                    return Err(problem.about(id).detail(format!("HTTP {status}")).into());
                }
                Err(unsent) => {
                    if attempt < TRIES {
                        std::thread::sleep(backoff(attempt));
                        continue;
                    }
                    return Err(Problem::from_request(label, id, unsent, |_| None).into());
                }
            }
        }
    }

    /// The words of one piece, on the video's clock, with those that are a neighbour's left out. A piece Groq cannot take just
    /// now goes to the other service when there is one.
    fn hear_piece(&self, key: &str, audio: &Path, piece: Piece, language: Option<&str>) -> Result<Heard> {
        let mut heard = paths::in_scratch_dir("groq", |workdir| {
            let file = workdir.join(media::UPLOAD_FILE);
            media::upload_piece(audio, piece.from, piece.until - piece.from, &file)?;
            let ask = |english: bool| -> Result<Heard> {
                let heard = self.parse(&self.send(key, &file, language, english)?, language)?;
                if let Ok(mut used) = self.used.lock() {
                    used.push(prices::groq_usage(&self.model, piece.until - piece.from));
                }
                Ok(heard)
            };
            // With the language left to Whisper, English is what it is taken to be; speech it finds is not is heard again
            // without the English sentence, which would pull it towards English. Not what it calls Urdu: that is listened to
            // again as Hindi anyway.
            let asked = match (language, ask(language.is_none_or(super::is_english))) {
                (None, Ok(heard)) if !matches!(heard.language.as_str(), "en" | "ur") && !heard.words.is_empty() => ask(false),
                (_, asked) => asked,
            };
            match (asked, &self.other) {
                (Ok(mut heard), _) => {
                    // The whole prompt, or only its style sentence, said back.
                    let english = language.is_none_or(super::is_english);
                    for hint in [self.prompt(english), english.then(|| ENGLISH_STYLE.to_string())].into_iter().flatten() {
                        drop_opening_echo(&mut heard.words, &hint);
                    }
                    Ok(heard)
                }
                (Err(error), Some(other)) if can_pass(&error) => {
                    tracing::warn!("Groq could not take a piece of the sound, so it goes to Deepgram: {error:#}");
                    other.hear(&file, language, &mut |_| {})
                }
                (Err(error), _) => Err(error),
            }
        })?;
        for word in &mut heard.words {
            word.start = ms(word.start + piece.from);
            word.end = ms(word.end + piece.from);
        }
        heard.words.retain(|word| {
            let middle = (word.start + word.end) / 2.0;
            middle >= piece.keep_from && middle < piece.keep_until
        });
        Ok(heard)
    }

    /// Hears the pieces numbered in `todo`, a few at a time. `on_done` is told on this thread as each one is answered. A
    /// failure stops the pieces that have not started.
    fn hear_pieces(
        &self,
        key: &str,
        audio: &Path,
        pieces: &[Piece],
        todo: &[usize],
        language: Option<&str>,
        on_done: &mut dyn FnMut(),
    ) -> Result<Vec<(usize, Heard)>> {
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let job = crate::credits::current();
        let mut heard = Vec::new();
        let mut failure = None;
        std::thread::scope(|scope| {
            let (answered, answers) = mpsc::channel();
            for _ in 0..self.at_once.clamp(1, todo.len().max(1)) {
                let answered = answered.clone();
                let (next, stop, job) = (&next, &stop, job.clone());
                scope.spawn(move || {
                    let _credits = crate::credits::enter_as(job);
                    while !stop.load(Ordering::SeqCst) {
                        let Some(&index) = todo.get(next.fetch_add(1, Ordering::SeqCst)) else { break };
                        let result = self.hear_piece(key, audio, pieces[index], language);
                        if result.is_err() {
                            stop.store(true, Ordering::SeqCst);
                        }
                        if answered.send((index, result)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(answered);
            for (index, result) in answers {
                match result {
                    Ok(result) => {
                        heard.push((index, result));
                        on_done();
                    }
                    Err(error) => {
                        failure.get_or_insert(error);
                    }
                }
            }
        });
        match failure {
            Some(error) => Err(error),
            None => Ok(heard),
        }
    }

    /// The words and the language out of Groq's reply. `asked` is the language the request named, if it named one.
    fn parse(&self, json: &str, asked: Option<&str>) -> Result<Heard> {
        let bad = || Problem::bad_reply(self.spec.label, self.spec.id);
        let reply: Reply = serde_json::from_str(json).map_err(|error| bad().detail(error.to_string()))?;
        if reply.words.is_none() && !reply.text.trim().is_empty() {
            return Err(bad().detail("no times for the words in the reply").into());
        }
        // A name that has no code is left empty: it is never sent back as a language, nor saved as one.
        let language = asked.map(str::to_string).or_else(|| reply.language.as_deref().map(|heard| code_of(heard).unwrap_or_default().to_string())).ok_or_else(|| bad().detail("no language in the reply"))?;
        Ok(Heard { language, words: words_of(&reply) })
    }
}

impl SpeechModel for Groq {
    fn id(&self) -> &str {
        self.spec.id
    }

    fn ready(&self) -> Result<()> {
        let key = self.spec.need_key()?;
        let checked = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(30))
            .timeout(Duration::from_secs(60))
            .build()
            .get(&format!("{}/models", self.address))
            .set("Authorization", &format!("Bearer {key}"))
            .call();
        tracing::info!(host = crate::logging::host_of(&self.address), accepted = checked.is_ok(), "speech key checked");
        checked.map(|_| ()).map_err(|error| Problem::from_request(self.spec.label, self.spec.id, error, |body| body["error"]["message"].as_str()).into())
    }

    fn keeps_mixed_languages(&self) -> bool {
        self.other.is_some()
    }

    fn listen_for(&self, terms: &[String]) {
        if let Ok(mut kept) = self.terms.lock() {
            *kept = terms.to_vec();
        }
        if let Some(other) = &self.other {
            other.listen_for(terms);
        }
    }

    fn take_usage(&self) -> Vec<SpeechUsage> {
        let mut used = self.used.lock().map(|mut used| std::mem::take(&mut *used)).unwrap_or_default();
        used.extend(self.other.iter().flat_map(Deepgram::take_usage));
        used
    }

    fn hear(&self, audio: &Path, language: Option<&str>, on_progress: &mut dyn FnMut(f64)) -> Result<Heard> {
        if language == Some(hindi::HINDI) {
            if let Some(other) = &self.other {
                return other.hear(audio, language, on_progress);
            }
        }
        // A language Groq has no code for would be refused after the sound is sent: it goes to the other service, or nowhere.
        let language = match language {
            Some(asked) => match (code_of(asked), &self.other) {
                (Some(code), _) => Some(code),
                (None, Some(other)) => return other.hear(audio, language, on_progress),
                (None, None) => {
                    return Err(Problem::new(Code::BadInput, format!("{} cannot transcribe the language \"{asked}\".", self.spec.label)).fix("Choose another language, or let it be detected.").into());
                }
            },
            None => None,
        };
        let key = self.spec.need_key()?;
        let duration = media::probe(audio)?.duration;
        let pieces = plan(duration, self.piece_seconds, &mut |at, within| quietest_near(audio, at, within));
        tracing::info!(speech = self.spec.id, pieces = pieces.len(), seconds = duration.round(), "sound cut into pieces");
        let every: Vec<usize> = (0..pieces.len()).collect();
        let mut done = 0;
        let mut heard = self.hear_pieces(&key, audio, &pieces, &every, language, &mut || {
            done += 1;
            on_progress(done as f64 / pieces.len() as f64);
        })?;
        heard.sort_by_key(|(index, _)| *index);
        // Left to find the language, each piece finds its own: a piece that found another one than most is heard again in that one.
        let main = main_language(heard.iter().map(|(_, heard)| heard));
        if let (None, Some((main, share))) = (language, &main) {
            let odd: Vec<usize> = heard.iter().filter(|(_, heard)| heard.language != *main && !heard.words.is_empty()).map(|(index, _)| *index).collect();
            if !odd.is_empty() && *share >= 0.6 {
                for (index, again) in self.hear_pieces(&key, audio, &pieces, &odd, Some(main), &mut || {})? {
                    heard[index].1 = again;
                }
            }
        }
        let language = language.map(str::to_string).or(main.map(|(main, _)| main)).unwrap_or_else(|| "en".to_string());
        let words = stitch(heard.into_iter().flat_map(|(_, heard)| heard.words));
        // Groq does not tell the voices apart: voices left by an earlier transcript are not this one's.
        if let Some(folder) = audio.parent() {
            if let Err(error) = speakers::save(folder, &[]) {
                tracing::warn!("the voices could not be cleared: {error}");
            }
        }
        Ok(Heard { language, words })
    }
}

/// Takes the prompt off the start of a reply where Whisper said it back: its own words from the first one, exactly, in
/// less time than anyone could say them. Anything else is kept, real talk that opens alike included.
fn drop_opening_echo(words: &mut Vec<Word>, prompt: &str) {
    let run = words.iter().zip(prompt.split_whitespace()).take_while(|(said, asked)| plain(&said.text) == plain(asked)).count();
    if run >= ECHO_WORDS && words[run - 1].end - words[0].start < run as f64 * ECHO_PACE {
        words.drain(..run);
    }
}

/// A refusal that is about this moment, not about the request: another service may well take it.
fn can_pass(error: &anyhow::Error) -> bool {
    matches!(Problem::of(error).code, Code::Busy | Code::ServiceDown | Code::TookTooLong | Code::NoCredit)
}

fn backoff(attempt: usize) -> Duration {
    // A test never waits a second between tries.
    let base = if cfg!(test) { 1 } else { 1000 };
    Duration::from_millis(base * 3u64.pow(attempt as u32 - 1))
}

/// A form with a file in it, as the upload wants it.
fn multipart(boundary: &str, fields: &[(&str, &str)], file_name: &str, file_type: &str, file: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(file.len() + 1024);
    for (name, value) in fields {
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").into_bytes());
    }
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: {file_type}\r\n\r\n").into_bytes());
    body.extend_from_slice(file);
    body.extend(format!("\r\n--{boundary}--\r\n").into_bytes());
    body
}

/// The language most of the words are in, and its share of them.
fn main_language<'a>(heard: impl Iterator<Item = &'a Heard>) -> Option<(String, f64)> {
    let mut words: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for heard in heard {
        if !heard.language.is_empty() {
            *words.entry(heard.language.as_str()).or_default() += heard.words.len();
        }
    }
    let total: usize = words.values().sum();
    words.into_iter().max_by_key(|(_, count)| *count).filter(|(_, count)| *count > 0).map(|(language, count)| (language.to_string(), count as f64 / total as f64))
}

/// The words of all the pieces as one run. A word on a cut whose two hearings differ by a little is kept once.
fn stitch(words: impl Iterator<Item = Word>) -> Vec<Word> {
    let mut all: Vec<Word> = Vec::new();
    for word in words {
        if all.last().is_some_and(|last| word.start < last.end && plain(&last.text) == plain(&word.text)) {
            continue;
        }
        all.push(word);
    }
    all
}

/// Every language Whisper knows, by the name it answers with and the code it is asked for by.
const LANGUAGES: [(&str, &str); 100] = [
    ("english", "en"), ("chinese", "zh"), ("german", "de"), ("spanish", "es"), ("russian", "ru"), ("korean", "ko"), ("french", "fr"), ("japanese", "ja"),
    ("portuguese", "pt"), ("turkish", "tr"), ("polish", "pl"), ("catalan", "ca"), ("dutch", "nl"), ("arabic", "ar"), ("swedish", "sv"), ("italian", "it"),
    ("indonesian", "id"), ("hindi", "hi"), ("finnish", "fi"), ("vietnamese", "vi"), ("hebrew", "he"), ("ukrainian", "uk"), ("greek", "el"), ("malay", "ms"),
    ("czech", "cs"), ("romanian", "ro"), ("danish", "da"), ("hungarian", "hu"), ("tamil", "ta"), ("norwegian", "no"), ("thai", "th"), ("urdu", "ur"),
    ("croatian", "hr"), ("bulgarian", "bg"), ("lithuanian", "lt"), ("latin", "la"), ("maori", "mi"), ("malayalam", "ml"), ("welsh", "cy"), ("slovak", "sk"),
    ("telugu", "te"), ("persian", "fa"), ("latvian", "lv"), ("bengali", "bn"), ("serbian", "sr"), ("azerbaijani", "az"), ("slovenian", "sl"), ("kannada", "kn"),
    ("estonian", "et"), ("macedonian", "mk"), ("breton", "br"), ("basque", "eu"), ("icelandic", "is"), ("armenian", "hy"), ("nepali", "ne"), ("mongolian", "mn"),
    ("bosnian", "bs"), ("kazakh", "kk"), ("albanian", "sq"), ("swahili", "sw"), ("galician", "gl"), ("marathi", "mr"), ("punjabi", "pa"), ("sinhala", "si"),
    ("khmer", "km"), ("shona", "sn"), ("yoruba", "yo"), ("somali", "so"), ("afrikaans", "af"), ("occitan", "oc"), ("georgian", "ka"), ("belarusian", "be"),
    ("tajik", "tg"), ("sindhi", "sd"), ("gujarati", "gu"), ("amharic", "am"), ("yiddish", "yi"), ("lao", "lo"), ("uzbek", "uz"), ("faroese", "fo"),
    ("haitian creole", "ht"), ("pashto", "ps"), ("turkmen", "tk"), ("nynorsk", "nn"), ("maltese", "mt"), ("sanskrit", "sa"), ("luxembourgish", "lb"), ("myanmar", "my"),
    ("tibetan", "bo"), ("tagalog", "tl"), ("malagasy", "mg"), ("assamese", "as"), ("tatar", "tt"), ("hawaiian", "haw"), ("lingala", "ln"), ("hausa", "ha"),
    ("bashkir", "ba"), ("javanese", "jw"), ("sundanese", "su"), ("cantonese", "yue"),
];

/// Other names the same languages go by.
const ALSO_CALLED: [(&str, &str); 12] = [
    ("burmese", "my"), ("valencian", "ca"), ("flemish", "nl"), ("haitian", "ht"), ("letzeburgesch", "lb"), ("pushto", "ps"), ("panjabi", "pa"),
    ("moldavian", "ro"), ("moldovan", "ro"), ("sinhalese", "si"), ("castilian", "es"), ("mandarin", "zh"),
];

/// The code Whisper is asked for `language` by, given as a code or a name; `None` for one it does not know.
fn code_of(language: &str) -> Option<&'static str> {
    let language = language.trim().to_lowercase();
    LANGUAGES
        .iter()
        .find(|(name, code)| *name == language || *code == language)
        .or_else(|| ALSO_CALLED.iter().find(|(name, _)| *name == language))
        .map(|(_, code)| *code)
}

/// The words of a reply. Whisper's word list has no punctuation, which sentences are made from, so each word is written as it is
/// in the reply's text; how sure it was comes from the segment the word is in.
fn words_of(reply: &Reply) -> Vec<Word> {
    let tokens: Vec<&str> = reply.text.split_whitespace().collect();
    let segments = reply.segments.as_deref().unwrap_or_default();
    let (mut next, mut segment) = (0, 0);
    let mut words = Vec::new();
    for said in reply.words.iter().flatten() {
        let bare = plain(&said.word);
        let found = (!bare.is_empty()).then(|| (next..tokens.len().min(next + 8)).find(|&at| plain(tokens[at]) == bare)).flatten();
        let text = match found {
            Some(at) => {
                next = at + 1;
                tokens[at]
            }
            None => said.word.trim(),
        };
        if text.is_empty() {
            continue;
        }
        let middle = (said.start + said.end) / 2.0;
        while segment + 1 < segments.len() && segments[segment].end <= middle {
            segment += 1;
        }
        let within = segments.get(segment);
        if within.is_some_and(|within| within.no_speech_prob > NO_SPEECH && within.avg_logprob < MADE_UP_LOGPROB) {
            continue;
        }
        words.push(Word {
            text: text.to_string(),
            start: ms(said.start),
            end: ms(said.end.max(said.start)),
            confidence: within.map_or(0.9, |within| within.avg_logprob.exp().clamp(0.0, 1.0)) as f32,
        });
    }
    words
}

#[derive(Deserialize)]
struct Reply {
    language: Option<String>,
    #[serde(default)]
    text: String,
    words: Option<Vec<Said>>,
    segments: Option<Vec<Segment>>,
}

#[derive(Deserialize)]
struct Said {
    word: String,
    start: f64,
    end: f64,
}

#[derive(Deserialize)]
struct Segment {
    end: f64,
    #[serde(default)]
    avg_logprob: f64,
    #[serde(default)]
    no_speech_prob: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::http::fake::{serve, Reply as Answer, Server};
    use crate::process::{scratch, with_home};
    use serde_json::json;

    /// A reply with these words (text, start, end) and this text.
    fn reply(language: &str, text: &str, words: &[(&str, f64, f64)]) -> Value {
        let words: Vec<Value> = words.iter().map(|(word, start, end)| json!({"word": word, "start": start, "end": end})).collect();
        json!({"language": language, "text": text, "words": words, "segments": [{"start": 0.0, "end": 1000.0, "text": text, "avg_logprob": -0.2, "no_speech_prob": 0.01}]})
    }

    fn answer(body: Value) -> Answer {
        Answer::json("200 OK", body)
    }

    fn deepgram_reply(seconds: f64) -> Value {
        json!({"metadata": {"duration": seconds}, "results": {"channels": [{"detected_language": "en", "alternatives": [{"words": [
            {"word": "haan", "start": 0.5, "end": 0.9, "confidence": 0.9, "punctuated_word": "हाँ।"}]}]}]}})
    }

    /// A WAV file of noise, `seconds` long, silent for half a second at each of `quiet_at`.
    fn sound(name: &str, seconds: f64, quiet_at: &[f64]) -> std::path::PathBuf {
        const RATE: u32 = 16_000;
        let count = (seconds * f64::from(RATE)) as usize;
        let data: Vec<u8> = (0..count)
            .flat_map(|at| {
                let time = at as f64 / f64::from(RATE);
                let silent = quiet_at.iter().any(|quiet| (time - quiet).abs() < 0.25);
                let sample: i16 = if silent { 0 } else { ((at * 7919 % 4001) as i16) - 2000 };
                sample.to_le_bytes()
            })
            .collect();
        let mut wav = Vec::from(*b"RIFF");
        wav.extend((36 + data.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        for part in [16u32.to_le_bytes().as_slice(), &1u16.to_le_bytes(), &1u16.to_le_bytes(), &RATE.to_le_bytes(), &(RATE * 2).to_le_bytes(), &2u16.to_le_bytes(), &16u16.to_le_bytes()] {
            wav.extend_from_slice(part);
        }
        wav.extend(b"data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(data);
        let file = scratch(name).join("speech.wav");
        std::fs::write(&file, wav).unwrap();
        file
    }

    fn groq(server: &Server, other: Option<&Server>) -> Groq {
        let spec = services::find("groq").unwrap();
        let other = other.map(|server| Deepgram::at(services::find("deepgram").unwrap(), server.url.clone()));
        Groq { at_once: 1, ..Groq::at(spec, server.url.clone(), other) }
    }

    /// Runs `body` with keys for both services in the environment.
    fn with_keys<T>(name: &str, body: impl FnOnce() -> T) -> T {
        with_home(name, || {
            std::env::set_var("CLIPKIT_GROQ_API_KEY", "gsk_fake");
            std::env::set_var("CLIPKIT_DEEPGRAM_API_KEY", "dg-fake");
            let result = body();
            std::env::remove_var("CLIPKIT_GROQ_API_KEY");
            std::env::remove_var("CLIPKIT_DEEPGRAM_API_KEY");
            result
        })
    }

    #[test]
    fn words_take_their_punctuation_from_the_text_and_their_confidence_from_their_segment() {
        let server = serve(Vec::new());
        let json = json!({"language": "English", "text": " So, it works. Really? Thanks",
            "words": [{"word": "So", "start": 0.1, "end": 0.3}, {"word": "it", "start": 0.4, "end": 0.5}, {"word": "works", "start": 0.5, "end": 0.9},
                {"word": "Really", "start": 1.2, "end": 1.6}, {"word": "Thanks", "start": 30.0, "end": 30.4}],
            "segments": [{"start": 0.0, "end": 1.0, "avg_logprob": -0.1, "no_speech_prob": 0.0}, {"start": 1.0, "end": 2.0, "avg_logprob": -0.9, "no_speech_prob": 0.1},
                {"start": 29.0, "end": 31.0, "avg_logprob": -1.4, "no_speech_prob": 0.95}]});
        let heard = groq(&server, None).parse(&json.to_string(), None).unwrap();
        assert_eq!(heard.language, "en");
        let said: Vec<&str> = heard.words.iter().map(|word| word.text.as_str()).collect();
        // The last one is something Whisper made up over silence.
        assert_eq!(said, ["So,", "it", "works.", "Really?"]);
        assert!(!heard.words[0].doubtful() && heard.words[3].doubtful());
        // A reply without word times cannot be used; silence can.
        assert!(groq(&server, None).parse(r#"{"language":"en","text":"hello"}"#, None).is_err());
        assert!(groq(&server, None).parse(r#"{"language":"en","text":""}"#, None).unwrap().words.is_empty());
    }

    #[test]
    fn a_long_sound_is_cut_at_quiet_moments_and_the_pieces_cover_it_once() {
        // No quiet moment to find: the cuts stay where they fall.
        let pieces = plan(2000.0, 900.0, &mut |at, _| at);
        assert_eq!(
            pieces,
            [
                Piece { from: 0.0, until: 904.0, keep_from: 0.0, keep_until: 900.0 },
                Piece { from: 896.0, until: 1804.0, keep_from: 900.0, keep_until: 1800.0 },
                Piece { from: 1796.0, until: 2000.0, keep_from: 1800.0, keep_until: f64::MAX },
            ]
        );
        // A short end is not worth a request of its own.
        assert_eq!(plan(930.0, 900.0, &mut |at, _| at).len(), 1);
        let audio = sound("groq-quiet", 30.0, &[10.6]);
        assert!((quietest_near(&audio, 10.0, 1.0) - 10.6).abs() < 0.2);
    }

    #[test]
    fn pieces_are_sent_and_their_words_come_back_on_the_videos_clock_with_what_each_cost() {
        with_keys("groq-pieces", || {
            // 70 s in pieces of 30: heard 0-33 and 27-63 and 57-70.
            let audio = sound("groq-pieces-sound", 70.0, &[30.0, 60.0]);
            let server = serve(vec![
                answer(reply("english", "One two.", &[("One", 1.0, 1.4), ("two", 31.0, 31.5)])),
                // "two" again, at 27 + 4: it belongs to the second piece's side of the cut, and "early" to the first's.
                answer(reply("english", "early Two three.", &[("early", 0.5, 0.9), ("Two", 4.0, 4.5), ("three", 6.0, 6.5)])),
                answer(reply("english", "Four.", &[("Four", 8.0, 8.5)])),
            ]);
            let model = Groq { piece_seconds: 30.0, ..groq(&server, None) };
            model.listen_for(&["Jensen Huang".to_string()]);
            let mut told = Vec::new();
            let heard = model.hear(&audio, Some("en"), &mut |done| told.push(done)).unwrap();
            let said: Vec<(&str, f64)> = heard.words.iter().map(|word| (word.text.as_str(), word.start.round())).collect();
            assert_eq!(said, [("One", 1.0), ("Two", 31.0), ("three.", 33.0), ("Four.", 65.0)]);
            assert_eq!(told.last(), Some(&1.0));
            let request = server.request(0);
            for part in ["POST /audio/transcriptions", "Bearer gsk_fake", "multipart/form-data", "whisper-large-v3-turbo", "verbose_json", "name=\"language\"\r\n\r\nen\r\n", "name=\"timestamp_granularities[]\"\r\n\r\nword\r\n", "Jensen Huang", "filename=\"speech.ogg\""] {
                assert!(request.contains(part), "{part}");
            }
            let used = model.take_usage();
            assert_eq!(used.len(), 3);
            let seconds: f64 = used.iter().map(|one| one.seconds).sum();
            assert!((seconds - 82.0).abs() < 1.5, "{seconds}");
            assert!((used.iter().map(|one| one.cost_usd).sum::<f64>() - seconds / 3600.0 * 0.04).abs() < 1e-9);
            assert!(model.take_usage().is_empty());
        });
    }

    #[test]
    fn a_piece_that_found_another_language_than_the_rest_is_heard_again_in_theirs() {
        with_keys("groq-language", || {
            let audio = sound("groq-language-sound", 70.0, &[30.0, 60.0]);
            let server = serve(vec![
                answer(reply("english", "a b c", &[("a", 1.0, 1.1), ("b", 2.0, 2.1), ("c", 3.0, 3.1)])),
                answer(reply("welsh", "x", &[("x", 10.0, 10.5)])),
                // Not English, so it is asked again without the English sentence.
                answer(reply("welsh", "x", &[("x", 10.0, 10.5)])),
                answer(reply("english", "d e f", &[("d", 5.0, 5.1), ("e", 6.0, 6.1), ("f", 7.0, 7.1)])),
                answer(reply("english", "why", &[("why", 10.0, 10.5)])),
            ]);
            let heard = Groq { piece_seconds: 30.0, ..groq(&server, None) }.hear(&audio, None, &mut |_| {}).unwrap();
            assert_eq!(heard.language, "en");
            assert_eq!(heard.words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>(), ["a", "b", "c", "why", "d", "e", "f"]);
            assert!(server.request(4).contains("name=\"language\"\r\n\r\nen\r\n") && !server.request(0).contains("name=\"language\""));
            assert!(server.request(1).contains(ENGLISH_STYLE) && !server.request(2).contains(ENGLISH_STYLE) && server.request(4).contains(ENGLISH_STYLE));
        });
    }

    /// Security review (cutquality) M2: the echo filter takes out real talk that begins as the style sentence does.
    /// FAILS at 80e0819.
    #[test]
    fn review_a_video_that_opens_like_the_style_sentence_keeps_its_words() {
        with_keys("groq-review-echo", || {
            let audio = sound("groq-review-echo-sound", 20.0, &[]);
            let server = serve(vec![answer(reply(
                "english",
                "Hello, this is a show about money.",
                &[("Hello", 0.4, 0.8), ("this", 0.9, 1.1), ("is", 1.1, 1.2), ("a", 1.2, 1.3), ("show", 1.4, 1.8), ("about", 1.9, 2.1), ("money", 2.2, 2.7)],
            ))]);
            let heard = groq(&server, None).hear(&audio, Some("en"), &mut |_| {}).unwrap();
            let said: Vec<&str> = heard.words.iter().map(|word| word.text.as_str()).collect();
            assert_eq!(said, ["Hello,", "this", "is", "a", "show", "about", "money."]);
        });
    }

    #[test]
    fn only_the_prompt_said_back_at_the_start_in_no_time_is_taken_off() {
        let left = |pace: f64, said: &str| {
            let mut words: Vec<Word> = said.split_whitespace().enumerate().map(|(at, text)| Word { text: text.into(), start: at as f64 * pace, end: (at + 1) as f64 * pace, confidence: 0.9 }).collect();
            drop_opening_echo(&mut words, ENGLISH_STYLE);
            words.into_iter().map(|word| word.text).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(left(0.02, "Hello. Um, this is a conversation, uh, written. So we start."), "So we start.");
        // The same said by a person takes a person's time; and elsewhere than the start it is left alone.
        assert_eq!(left(0.3, "Hello. Um, this is a show."), "Hello. Um, this is a show.");
        assert_eq!(left(0.02, "So. Hello, um, this is a show."), "So. Hello, um, this is a show.");
    }

    #[test]
    fn english_is_asked_for_with_its_fillers_and_they_come_back_with_their_times() {
        with_keys("groq-fillers", || {
            let audio = sound("groq-fillers-sound", 20.0, &[]);
            // A reply as Whisper writes it with the prompt, which it first said back over the silence at the start.
            let server = serve(vec![
                answer(reply(
                    "english",
                    "Hello. Um, this is a conversation. Umm, so we, uh, start.",
                    &[("Hello", 0.0, 0.0), ("Um", 0.0, 0.1), ("this", 0.1, 0.1), ("is", 0.1, 0.2), ("a", 0.2, 0.2), ("conversation", 0.2, 0.3), ("Umm", 0.4, 0.9), ("so", 1.0, 1.2), ("we", 1.2, 1.4), ("uh", 1.6, 2.1), ("start", 2.3, 2.8)],
                )),
                answer(reply("spanish", "Hola.", &[("Hola", 1.0, 1.4)])),
            ]);
            let model = groq(&server, None);
            model.listen_for(&["Jensen Huang".to_string()]);
            let heard = model.hear(&audio, Some("en"), &mut |_| {}).unwrap();
            let said: Vec<(&str, f64, f64)> = heard.words.iter().map(|word| (word.text.as_str(), word.start, word.end)).collect();
            assert_eq!(said, [("Umm,", 0.4, 0.9), ("so", 1.0, 1.2), ("we,", 1.2, 1.4), ("uh,", 1.6, 2.1), ("start.", 2.3, 2.8)]);
            // The names first, the style last.
            assert!(server.request(0).contains(&format!("Jensen Huang, and more. {ENGLISH_STYLE}")));
            model.hear(&audio, Some("es"), &mut |_| {}).unwrap();
            assert!(!server.request(1).contains(ENGLISH_STYLE));
        });
    }

    #[test]
    fn hindi_goes_to_deepgram_and_english_to_groq() {
        with_keys("groq-route", || {
            let audio = sound("groq-route-sound", 20.0, &[]);
            let (near, far) = (serve(vec![answer(reply("english", "Hi.", &[("Hi", 1.0, 1.4)]))]), serve(vec![answer(deepgram_reply(20.0))]));
            let model = groq(&near, Some(&far));
            assert!(model.keeps_mixed_languages() && !groq(&near, None).keeps_mixed_languages());
            assert_eq!(model.hear(&audio, Some("hi"), &mut |_| {}).unwrap().words[0].text, "हाँ।");
            assert_eq!((near.count(), far.count()), (0, 1));
            assert!(far.request(0).contains("language=multi"));
            assert_eq!(model.hear(&audio, Some("en"), &mut |_| {}).unwrap().words[0].text, "Hi.");
            assert_eq!((near.count(), far.count()), (1, 1));
            let used = model.take_usage();
            let by: Vec<(&str, f64)> = used.iter().map(|one| (one.provider.as_str(), one.seconds)).collect();
            assert_eq!(by, [("groq", 20.0), ("deepgram", 20.0)]);
            assert!((used[1].cost_usd - 20.0 / 60.0 * prices::DEEPGRAM_MULTI_PER_MINUTE).abs() < 1e-9);
        });
    }

    #[test]
    fn a_busy_groq_is_tried_again_and_then_the_piece_goes_to_deepgram() {
        with_keys("groq-busy", || {
            let audio = sound("groq-busy-sound", 12.0, &[]);
            let busy = || Answer::json("503 Service Unavailable", json!({"error": {"message": "over capacity"}}));
            let (near, far) = (serve(vec![busy(), busy(), busy()]), serve(vec![answer(deepgram_reply(12.0))]));
            let heard = groq(&near, Some(&far)).hear(&audio, Some("en"), &mut |_| {}).unwrap();
            assert_eq!((heard.words.len(), near.count(), far.count()), (1, 3, 1));
            // Told to wait for minutes, it does not.
            let mut limited = Answer::json("429 Too Many Requests", json!({"error": {"message": "rate limit"}}));
            limited.headers.push(("Retry-After", "600".into()));
            let (near, far) = (serve(vec![limited]), serve(vec![answer(deepgram_reply(12.0))]));
            groq(&near, Some(&far)).hear(&audio, Some("en"), &mut |_| {}).unwrap();
            assert_eq!((near.count(), far.count()), (1, 1));
        });
    }

    #[test]
    fn with_no_other_service_a_refusal_is_the_persons_to_see() {
        with_keys("groq-refused", || {
            let audio = sound("groq-refused-sound", 12.0, &[]);
            let server = serve(vec![Answer::json("401 Unauthorized", json!({"error": {"message": "Invalid API Key"}}))]);
            let problem = Problem::of(&groq(&server, None).hear(&audio, Some("en"), &mut |_| {}).err().unwrap());
            assert_eq!((problem.code, problem.subject.as_deref(), server.count()), (Code::KeyRefused, Some("groq"), 1));
        });
    }

    #[test]
    fn a_video_transcribed_with_groq_keeps_its_words_and_what_was_billed() {
        with_keys("groq-transcribe", || {
            let audio = sound("groq-transcribe-sound", 12.0, &[]);
            let folder = audio.parent().unwrap().to_path_buf();
            std::fs::write(folder.join("speakers.json"), "[]").unwrap();
            let server = serve(vec![answer(json!({"data": []})), answer(reply("english", "It works. It does.", &[("It", 0.5, 0.7), ("works", 0.8, 1.2), ("It", 2.0, 2.2), ("does", 2.3, 2.6)]))]);
            let (_, transcript) = super::super::transcribe(&folder, &groq(&server, None), None, &mut |_| {}).unwrap();
            assert_eq!((transcript.model.as_str(), transcript.language.as_str(), transcript.sentences.len()), ("groq", "en", 2));
            assert!(server.request(0).starts_with("GET /models"));
            assert!(!folder.join("speakers.json").exists());
            let billed = super::super::usage::saved(&folder).used;
            assert_eq!((billed.len(), billed[0].seconds), (1, 12.0));
        });
    }
}
