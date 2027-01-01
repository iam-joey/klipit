//! Deepgram: a cloud speech service, used with the user's own key.
//!
//! The audio is sent in one request and every word comes back with its start
//! and end time, in about a minute for a 2-hour recording.

use std::io::Read;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;

use super::hindi;
use super::services::{with_upload_copy, Counted, ServiceSpec};
use super::speakers::{self, Voice};
use super::{ms, Heard, SpeechModel, Word};
use crate::intake::media;
use crate::model::prices::{self, SpeechUsage};
use crate::model::privacy;
use crate::problem::{Code, Problem};

const ADDRESS: &str = "https://api.deepgram.com";
const MODEL: &str = "nova-3";
/// What nova-3 is asked for when the speech is Hindi or Hinglish. Asked for plain Hindi it writes English names and words
/// wrongly (Jensen Huang as "जेनसन हुआ"), and asked to find the language itself it calls Hinglish English and then drops every
/// Hindi word. `multi` listens for each word in whichever of its languages it is: Hindi in Devanagari, English in English.
const MIXED: &str = "multi";
/// Deepgram gives up on a recording it cannot finish in ten minutes.
const LONGEST_WAIT: Duration = Duration::from_secs(11 * 60);
/// How much of the work sending the audio is. The rest is Deepgram listening.
pub(super) const SENDING: f64 = 0.5;
/// The most of a reply that is read: far more than a day of speech needs.
const LARGEST_REPLY: u64 = 200 * 1024 * 1024;

pub struct Deepgram {
    spec: &'static ServiceSpec,
    address: String,
    /// Whether it is told not to keep the sound or learn from it (`mip_opt_out`).
    opt_out: bool,
    /// Names and subjects of the video, which it is told to listen for (nova-3's key terms).
    terms: Mutex<Vec<String>>,
    /// The requests answered since they were last asked for (see [`SpeechModel::take_usage`]).
    used: Mutex<Vec<SpeechUsage>>,
}

impl Deepgram {
    pub fn connect(spec: &'static ServiceSpec) -> Box<dyn SpeechModel> {
        Box::new(Self::new(spec))
    }

    pub(super) fn new(spec: &'static ServiceSpec) -> Self {
        Self::at(spec, crate::model::http::base_url("CLIPKIT_DEEPGRAM_BASE_URL", ADDRESS))
    }

    pub(super) fn at(spec: &'static ServiceSpec, address: String) -> Self {
        Self { spec, address, opt_out: privacy::on(privacy::DEEPGRAM_OPT_OUT), terms: Mutex::new(Vec::new()), used: Mutex::new(Vec::new()) }
    }

    /// Notes what a request that was answered is billed for: the seconds the reply says it heard.
    fn note_usage(&self, reply: &str, language: Option<&str>) {
        let seconds = serde_json::from_str::<Value>(reply).ok().and_then(|reply| reply["metadata"]["duration"].as_f64()).unwrap_or_default();
        if let Ok(mut used) = self.used.lock() {
            used.push(prices::deepgram_usage(MODEL, language == Some(hindi::HINDI), seconds));
        }
    }

    fn agent(&self) -> ureq::Agent {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(30))
            .timeout_read(LONGEST_WAIT)
            .timeout_write(Duration::from_secs(120))
            .build()
    }

    /// Asks Deepgram something harmless, to learn whether it accepts `key`.
    fn check(&self, key: &str) -> Result<()> {
        let request = self
            .agent()
            .get(&format!("{}/v1/projects", self.address))
            .set("Authorization", &format!("Token {key}"));
        let host = crate::logging::host_of(&self.address);
        let checked = request.call();
        tracing::info!(host, accepted = checked.is_ok(), "speech key checked");
        checked
            .map(|_| ())
            .map_err(|error| self.problem(error, None).into())
    }

    /// Sends one sound file and returns Deepgram's reply as it came. The video's key terms go with it; a request that Deepgram
    /// refuses because of them (a language that does not take them) is sent again without them. Filler words are only
    /// documented for English, so a request left to find the language that is refused is also tried without them.
    fn listen(
        &self,
        key: &str,
        audio: &Path,
        language: Option<&str>,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<String> {
        let mut terms = self.terms.lock().map(|terms| terms.clone()).unwrap_or_default();
        // Deepgram leaves "um" and "uh" out unless asked for them, and there is nothing to cut that it did not write.
        let mut fillers = language.is_none_or(super::is_english);
        let mut first = None;
        loop {
            match self.send(key, audio, language, &terms, fillers, on_progress) {
                Err(error) if !terms.is_empty() && refused_key_terms(&error) => {
                    tracing::info!("the speech service does not take key terms here, so it is asked without them");
                    terms.clear();
                }
                Err(error) if fillers && language.is_none() && refused(&error) => {
                    tracing::warn!("the speech service refused the request, so it is asked without filler words");
                    fillers = false;
                    first = Some(error);
                }
                // If that was not it, the first refusal is the one to report.
                reply => return reply.map_err(|error| first.unwrap_or(error)),
            }
        }
    }

    /// One request for the words of `audio`, listening for `terms`.
    fn send(
        &self,
        key: &str,
        audio: &Path,
        language: Option<&str>,
        terms: &[String],
        fillers: bool,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<String> {
        let size = audio.metadata()?.len();
        let mut request = self
            .agent()
            .post(&format!("{}/v1/listen", self.address))
            .set("Authorization", &format!("Token {key}"))
            .set("Content-Type", media::UPLOAD_TYPE)
            .set("Content-Length", &size.to_string())
            .query("model", MODEL)
            // Full stops, commas and capitals, with still one entry for each word said.
            .query("punctuate", "true")
            // Which voice says each word, for the layouts to tell who is talking.
            .query("diarize", "true");
        if self.opt_out {
            request = request.query("mip_opt_out", "true");
        }
        request = match language {
            Some(hindi::HINDI) => request.query("language", MIXED),
            Some(language) => request.query("language", language),
            None => request.query("detect_language", "true"),
        };
        if fillers {
            request = request.query("filler_words", "true");
        }
        for term in terms {
            request = request.query("keyterm", term);
        }
        let began = std::time::Instant::now();
        let mut sent = 0;
        let on_read = |bytes: usize| {
            sent += bytes as u64;
            on_progress(SENDING * sent as f64 / size.max(1) as f64);
        };
        // The file goes out as it is read, and is never held in memory.
        let response = request
            .send(Counted {
                inner: std::fs::File::open(audio)?,
                on_read,
            })
            .map_err(|error| {
                tracing::warn!(
                    host = crate::logging::host_of(&self.address),
                    audio_bytes = size,
                    secs = crate::logging::secs(began.elapsed()),
                    "speech service request failed: {error}"
                );
                self.problem(error, language)
            })?;
        tracing::info!(
            host = crate::logging::host_of(&self.address),
            status = response.status(),
            audio_bytes = size,
            key_terms = terms.len(),
            secs = crate::logging::secs(began.elapsed()),
            "speech service answered"
        );
        let mut reply = String::new();
        response
            .into_reader()
            .take(LARGEST_REPLY)
            .read_to_string(&mut reply)
            .map_err(|error| self.bad_reply().detail(error.to_string()))?;
        Ok(reply)
    }

    /// Reads the words and the language out of Deepgram's reply. `asked` is
    /// the language the request named, if it named one.
    #[cfg(test)]
    fn parse_reply(&self, json: &str, asked: Option<&str>) -> Result<Heard> {
        Ok(self.parse(json, asked)?.0)
    }

    /// The words, the language and the stretches of each voice.
    fn parse(&self, json: &str, asked: Option<&str>) -> Result<(Heard, Vec<Voice>)> {
        let reply: Reply = serde_json::from_str(json)
            .map_err(|error| self.bad_reply().detail(error.to_string()))?;
        let Some(channel) = reply.results.channels.into_iter().next() else {
            return Err(self
                .bad_reply()
                .detail("no sound channel in the reply")
                .into());
        };
        // "en-US" -> "en", as everywhere else.
        let language = asked
            .or(channel.detected_language.as_deref())
            .and_then(|code| code.split('-').next())
            .ok_or_else(|| self.bad_reply().detail("no language in the reply"))?
            .to_string();
        let spoken_words = channel
            .alternatives
            .into_iter()
            .next()
            .map(|best| best.words)
            .unwrap_or_default();
        let voices = speakers::voices(
            spoken_words
                .iter()
                .map(|spoken| (spoken.start, spoken.end, spoken.speaker)),
        );
        let words = spoken_words
            .into_iter()
            .map(|spoken| Word {
                text: tidy(spoken.punctuated_word.unwrap_or(spoken.word)),
                start: ms(spoken.start),
                end: ms(spoken.end),
                confidence: spoken.confidence,
            })
            .collect();
        Ok((Heard { language, words }, voices))
    }

    fn bad_reply(&self) -> Problem {
        Problem::bad_reply(self.spec.label, self.spec.id)
    }

    /// What a failed request means. Most refusals mean the same at every
    /// service; three are Deepgram's own, and it tells them apart only by its
    /// wording. `language` is the one the request asked for, if any.
    fn problem(&self, error: ureq::Error, language: Option<&str>) -> Problem {
        let (label, id) = (self.spec.label, self.spec.id);
        let (status, response) = match error {
            ureq::Error::Status(status, response) => (status, response),
            unsent => return Problem::from_request(label, id, unsent, |_| None),
        };
        let said = response
            .into_json::<Value>()
            .ok()
            .and_then(|body| body["err_msg"].as_str().map(str::to_owned))
            .unwrap_or_default();
        let own = match (status, language) {
            (400, _) if said.contains("corrupt or unsupported") => Problem::new(
                Code::BadFile,
                format!("{label} could not read this recording."),
            ),
            (400, Some(language)) if said.contains("model/language/tier") => Problem::new(
                Code::BadInput,
                format!("{label} cannot transcribe the language \"{language}\"."),
            )
            .fix("Choose another language, or let it be detected."),
            (422, _) => Problem::new(
                Code::Interrupted,
                format!("The upload to {label} was cut off."),
            )
            .fix("Check the internet connection and try again."),
            _ => return Problem::from_http(label, id, status, (!said.is_empty() && !crate::mode::on_a_server()).then_some(said)),
        };
        // On a server the service's own words are not passed on.
        let said = if crate::mode::on_a_server() { String::new() } else { said };
        own.about(id).detail(format!("HTTP {status} {said}").trim_end())
    }
}

impl SpeechModel for Deepgram {
    fn id(&self) -> &str {
        self.spec.id
    }

    fn ready(&self) -> Result<()> {
        self.check(&self.spec.need_key()?)
    }

    fn keeps_mixed_languages(&self) -> bool {
        true
    }

    fn listen_for(&self, terms: &[String]) {
        if let Ok(mut kept) = self.terms.lock() {
            *kept = terms.to_vec();
        }
    }

    fn hear(
        &self,
        audio: &Path,
        language: Option<&str>,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Heard> {
        let key = self.spec.need_key()?;
        let reply = with_upload_copy(audio, |upload| {
            self.listen(&key, upload, language, on_progress)
        })?;
        self.note_usage(&reply, language);
        let (heard, voices) = self.parse(&reply, language)?;
        // The voices are kept next to the sound; not having them only costs the layouts a clue.
        if let Some(folder) = audio.parent() {
            if let Err(error) = speakers::save(folder, &voices) {
                tracing::warn!("the voices could not be saved: {error}");
            }
        }
        Ok(heard)
    }

    fn take_usage(&self) -> Vec<SpeechUsage> {
        self.used.lock().map(|mut used| std::mem::take(&mut *used)).unwrap_or_default()
    }
}

/// Whether Deepgram refused what was asked, not the file or the key.
fn refused(error: &anyhow::Error) -> bool {
    let problem = Problem::of(error);
    problem.code != Code::BadFile && problem.detail.as_deref().is_some_and(|detail| detail.starts_with("HTTP 400"))
}

/// Whether Deepgram refused a request because of its key terms: a 400 that names them.
fn refused_key_terms(error: &anyhow::Error) -> bool {
    let problem = Problem::of(error);
    problem.detail.as_deref().is_some_and(|detail| detail.starts_with("HTTP 400") && detail.to_lowercase().contains("keyterm"))
}

/// A word Deepgram wrote as "Goa,." (a comma and a full stop, when the person is cut off by the other voice) ends on the
/// full stop alone.
fn tidy(word: String) -> String {
    match word.strip_suffix(",.") {
        Some(bare) => format!("{bare}."),
        None => word,
    }
}

#[derive(Deserialize)]
struct Reply {
    results: Results,
}

#[derive(Deserialize)]
struct Results {
    channels: Vec<Channel>,
}

#[derive(Deserialize)]
struct Channel {
    detected_language: Option<String>,
    alternatives: Vec<Alternative>,
}

#[derive(Deserialize)]
struct Alternative {
    words: Vec<Spoken>,
}

#[derive(Deserialize)]
struct Spoken {
    word: String,
    /// The word with its capital letter and punctuation: "Yeah."
    punctuated_word: Option<String>,
    start: f64,
    end: f64,
    confidence: f32,
    /// The voice that says it, when the request asked for voices to be told apart.
    speaker: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::http::fake::{serve, Reply as Answer};
    use crate::process::{json_reply, scratch, serve_once};
    use crate::speech::services;

    const REPLY: &str = r#"{"metadata":{"duration":2.1},"results":{"channels":[{"detected_language":"en","language_confidence":0.99,
        "alternatives":[{"transcript":"Yeah. it works","words":[
            {"word":"yeah","start":0.08,"end":0.32,"confidence":0.9975586,"punctuated_word":"Yeah."},
            {"word":"it","start":0.5,"end":0.61,"confidence":0.4},
            {"word":"works","start":0.61,"end":1.0499999,"confidence":0.93,"punctuated_word":"works"}]}]}]}}"#;

    /// Deepgram pointed at a stand-in server that gives one fixed answer.
    fn stand_in(
        status: &'static str,
        body: &'static str,
    ) -> (Deepgram, std::thread::JoinHandle<String>) {
        let (address, server) = serve_once(move |_| json_reply(status, body));
        (
            Deepgram::at(services::find("deepgram").unwrap(), address),
            server,
        )
    }

    /// Deepgram pointed at nothing at all.
    fn offline() -> Deepgram {
        Deepgram::at(services::find("deepgram").unwrap(), "http://127.0.0.1:9".into())
    }

    fn sound(name: &str) -> std::path::PathBuf {
        let audio = scratch(name).join("speech.ogg");
        std::fs::write(&audio, b"pretend sound").unwrap();
        audio
    }

    #[test]
    fn reads_words_times_and_language() {
        let deepgram = offline();
        let heard = deepgram.parse_reply(REPLY, None).unwrap();
        assert_eq!(heard.language, "en");
        let read: Vec<(&str, f64, f64)> = heard
            .words
            .iter()
            .map(|word| (word.text.as_str(), word.start, word.end))
            .collect();
        assert_eq!(
            read,
            [
                ("Yeah.", 0.08, 0.32),
                ("it", 0.5, 0.61),
                ("works", 0.61, 1.05)
            ]
        );
        assert!(heard.words[1].doubtful() && !heard.words[0].doubtful());
        // The language asked for wins over the one detected.
        assert_eq!(
            deepgram.parse_reply(REPLY, Some("hi")).unwrap().language,
            "hi"
        );
    }

    #[test]
    fn a_comma_and_a_full_stop_on_one_word_are_a_full_stop() {
        assert_eq!(tidy("Goa,.".into()), "Goa.");
        assert_eq!(tidy("Goa,".into()), "Goa,");
        assert_eq!(tidy("...".into()), "...");
        let reply = r#"{"results":{"channels":[{"detected_language":"en","alternatives":[{"words":[
            {"word":"goa","start":0.1,"end":0.5,"confidence":0.8,"punctuated_word":"Goa,."}]}]}]}}"#;
        assert_eq!(offline().parse_reply(reply, None).unwrap().words[0].text, "Goa.");
    }

    #[test]
    fn a_reply_that_cannot_be_read_is_a_bad_reply() {
        let deepgram = offline();
        for reply in [
            "<html>502 Bad Gateway</html>",
            r#"{"results":{"channels":[]}}"#,
            r#"{"results":{"channels":[{"alternatives":[]}]}}"#,
            &REPLY[..REPLY.len() / 2],
        ] {
            let problem = Problem::of(&deepgram.parse_reply(reply, None).err().unwrap());
            assert_eq!(
                (problem.code, problem.message.as_str()),
                (
                    Code::BadReply,
                    "Deepgram answered with something that could not be read."
                ),
                "{reply}"
            );
        }
    }

    #[test]
    fn silence_is_a_reply_with_no_words() {
        let reply = r#"{"results":{"channels":[{"detected_language":"en","alternatives":[{"transcript":"","words":[]}]}]}}"#;
        assert!(offline().parse_reply(reply, None).unwrap().words.is_empty());
    }

    #[test]
    fn the_voices_of_a_reply_become_stretches_and_a_reply_without_them_has_none() {
        let reply = r#"{"results":{"channels":[{"detected_language":"en","alternatives":[{"words":[
            {"word":"hi","start":0.1,"end":0.3,"confidence":0.9,"speaker":0},
            {"word":"there","start":0.4,"end":0.8,"confidence":0.9,"speaker":0},
            {"word":"yes","start":1.0,"end":1.3,"confidence":0.9,"speaker":2}]}]}]}}"#;
        let (heard, voices) = offline().parse(reply, None).unwrap();
        assert_eq!(heard.words.len(), 3);
        assert_eq!(
            voices.iter().map(|voice| (voice.start, voice.end, voice.speaker)).collect::<Vec<_>>(),
            [(0.1, 0.8, 0), (1.0, 1.3, 2)]
        );
        assert!(offline().parse(REPLY, None).unwrap().1.is_empty());
    }

    #[test]
    fn sends_the_sound_with_the_key_and_reports_progress() {
        let (deepgram, server) = stand_in("200 OK", REPLY);
        let mut progress = Vec::new();
        let reply = deepgram
            .listen("test-key", &sound("deepgram-send"), None, &mut |done| {
                progress.push(done)
            })
            .unwrap();
        assert_eq!(deepgram.parse_reply(&reply, None).unwrap().words.len(), 3);

        let request = server.join().unwrap();
        assert!(
            request
                .starts_with("POST /v1/listen?model=nova-3&punctuate=true&diarize=true&mip_opt_out=true&detect_language=true&filler_words=true "),
            "{request}"
        );
        assert!(
            request
                .to_lowercase()
                .contains("authorization: token test-key"),
            "{request}"
        );
        assert!(request.ends_with("pretend sound"), "{request}");
        assert!(progress.contains(&SENDING), "{progress:?}");
    }

    #[test]
    fn the_opt_out_can_be_turned_off() {
        let (deepgram, server) = stand_in("200 OK", REPLY);
        let deepgram = Deepgram { opt_out: false, ..deepgram };
        deepgram.listen("test-key", &sound("deepgram-no-opt-out"), Some("en"), &mut |_| {}).unwrap();
        assert!(!server.join().unwrap().contains("mip_opt_out"));
    }

    #[test]
    fn hindi_is_asked_for_as_a_mix_of_languages() {
        let (deepgram, server) = stand_in("200 OK", REPLY);
        deepgram
            .listen(
                "test-key",
                &sound("deepgram-language"),
                Some("hi"),
                &mut |_| {},
            )
            .unwrap();
        assert!(server
            .join()
            .unwrap()
            .starts_with("POST /v1/listen?model=nova-3&punctuate=true&diarize=true&mip_opt_out=true&language=multi "));
    }

    #[test]
    fn a_language_other_than_hindi_is_asked_for_as_it_is() {
        let (deepgram, server) = stand_in("200 OK", REPLY);
        deepgram
            .listen("test-key", &sound("deepgram-english"), Some("en"), &mut |_| {})
            .unwrap();
        assert!(server
            .join()
            .unwrap()
            .starts_with("POST /v1/listen?model=nova-3&punctuate=true&diarize=true&mip_opt_out=true&language=en&filler_words=true "));
    }

    #[test]
    fn fillers_come_back_with_their_times() {
        // A reply as Deepgram gives it with `filler_words=true`.
        let reply = r#"{"results":{"channels":[{"detected_language":"en","alternatives":[{"words":[
            {"word":"um","start":0.4,"end":0.9,"confidence":0.8,"punctuated_word":"Um,"},
            {"word":"so","start":1.0,"end":1.2,"confidence":0.99,"punctuated_word":"so"},
            {"word":"uh","start":1.6,"end":2.1,"confidence":0.7,"punctuated_word":"uh,"}]}]}]}}"#;
        let (deepgram, _server) = stand_in("200 OK", REPLY);
        let heard = deepgram.parse_reply(reply, Some("en")).unwrap();
        let said: Vec<(&str, f64, f64)> = heard.words.iter().map(|word| (word.text.as_str(), word.start, word.end)).collect();
        assert_eq!(said, [("Um,", 0.4, 0.9), ("so", 1.0, 1.2), ("uh,", 1.6, 2.1)]);
    }

    #[test]
    fn a_refusal_of_filler_words_is_asked_again_without_them() {
        let server = serve(vec![Answer::json("400 Bad Request", serde_json::json!({"err_code": "Bad Request", "err_msg": "Unsupported parameter."})), Answer::json("200 OK", serde_json::from_str(REPLY).unwrap())]);
        let deepgram = Deepgram::at(services::find("deepgram").unwrap(), server.url.clone());
        deepgram.listen("test-key", &sound("deepgram-no-fillers"), None, &mut |_| {}).unwrap();
        assert!(server.request(0).contains("filler_words=true") && !server.request(1).contains("filler_words"));
    }

    #[test]
    fn every_way_deepgram_says_no_has_its_own_plain_message() {
        let cases = [
            (
                "401 Unauthorized",
                r#"{"err_code":"INVALID_AUTH","err_msg":"Invalid credentials."}"#,
                Code::KeyRefused,
                "Deepgram did not accept the key.",
            ),
            (
                "402 Payment Required",
                r#"{"err_code":"ASR_PAYMENT_REQUIRED","err_msg":"Project does not have enough credits."}"#,
                Code::NoCredit,
                "The Deepgram account has no credit left.",
            ),
            (
                "403 Forbidden",
                r#"{"err_code":"INSUFFICIENT_PERMISSIONS","err_msg":"Project does not have access to the requested model."}"#,
                Code::KeyRefused,
                "This Deepgram key is not allowed to do that.",
            ),
            (
                "429 Too Many Requests",
                r#"{"err_code":"TOO_MANY_REQUESTS","err_msg":"Too many requests. Please try again later"}"#,
                Code::Busy,
                "Deepgram is not taking more requests right now.",
            ),
            (
                "504 Gateway Timeout",
                "",
                Code::TookTooLong,
                "Deepgram took too long and gave up.",
            ),
            (
                "503 Service Unavailable",
                "<html>down</html>",
                Code::ServiceDown,
                "Deepgram is having trouble at its end.",
            ),
            (
                "422 Unprocessable Entity",
                r#"{"err_code":"ASR_UNPROCESSABLE_ENTITY","err_msg":"Unable to read the entire client request."}"#,
                Code::Interrupted,
                "The upload to Deepgram was cut off.",
            ),
            (
                "400 Bad Request",
                r#"{"err_code":"Bad Request","err_msg":"Bad Request: failed to process audio: corrupt or unsupported data"}"#,
                Code::BadFile,
                "Deepgram could not read this recording.",
            ),
            (
                "400 Bad Request",
                r#"{"err_code":"INVALID_QUERY_PARAMETER","err_msg":"Invalid query string."}"#,
                Code::Refused,
                "Deepgram refused the request: Invalid query string.",
            ),
        ];
        for (status, body, code, message) in cases {
            let (deepgram, server) = stand_in(status, body);
            let problem = Problem::of(
                &deepgram
                    .listen("test-key", &sound("deepgram-refused"), None, &mut |_| {})
                    .unwrap_err(),
            );
            server.join().unwrap();
            assert_eq!(
                (problem.code, problem.message.as_str()),
                (code, message),
                "{status}"
            );
            assert_eq!(problem.subject.as_deref(), Some("deepgram"));
        }
    }

    #[test]
    fn a_language_deepgram_does_not_know_is_named() {
        let (deepgram, server) = stand_in(
            "400 Bad Request",
            r#"{"err_code":"Bad Request","err_msg":"Bad Request: No such model/language/tier combination found."}"#,
        );
        let problem = Problem::of(
            &deepgram
                .listen("test-key", &sound("deepgram-zz"), Some("zz"), &mut |_| {})
                .unwrap_err(),
        );
        server.join().unwrap();
        assert_eq!((problem.code, problem.to_string().as_str()), (Code::BadInput, "Deepgram cannot transcribe the language \"zz\". Choose another language, or let it be detected."));
    }

    #[test]
    fn no_internet_is_told_apart_from_a_refusal() {
        let problem = Problem::of(
            &offline()
                .listen("test-key", &sound("deepgram-offline"), None, &mut |_| {})
                .unwrap_err(),
        );
        assert_eq!(
            (problem.code, problem.message.as_str()),
            (Code::NoInternet, "Could not reach Deepgram.")
        );
        assert_eq!(
            Problem::of(&offline().check("test-key").unwrap_err()).code,
            Code::NoInternet
        );
    }

    #[test]
    fn checks_a_key_without_sending_any_sound() {
        let (deepgram, server) =
            stand_in("200 OK", r#"{"projects":[{"project_id":"p","name":"n"}]}"#);
        deepgram.check("test-key").unwrap();
        assert!(server.join().unwrap().starts_with("GET /v1/projects "));

        let (deepgram, server) = stand_in(
            "401 Unauthorized",
            r#"{"err_code":"INVALID_AUTH","err_msg":"Invalid credentials."}"#,
        );
        assert_eq!(
            Problem::of(&deepgram.check("wrong").unwrap_err()).code,
            Code::KeyRefused
        );
        server.join().unwrap();
    }

    #[test]
    fn the_names_of_the_video_go_with_the_request_as_key_terms_and_without_names_nothing_is_added() {
        let (deepgram, server) = stand_in("200 OK", REPLY);
        deepgram.listen_for(&["Jensen Huang".to_string(), "Nvidia".to_string()]);
        deepgram.listen("test-key", &sound("deepgram-terms"), Some("en"), &mut |_| {}).unwrap();
        let request = server.join().unwrap();
        assert!(
            request.starts_with("POST /v1/listen?model=nova-3&punctuate=true&diarize=true&mip_opt_out=true&language=en&filler_words=true&keyterm=Jensen+Huang&keyterm=Nvidia "),
            "{request}"
        );
        // Hindi is still asked for as the mix of languages, with the terms.
        let (deepgram, server) = stand_in("200 OK", REPLY);
        deepgram.listen_for(&["Narasimha Rao".to_string()]);
        deepgram.listen("test-key", &sound("deepgram-terms-hi"), Some("hi"), &mut |_| {}).unwrap();
        assert!(server.join().unwrap().contains("language=multi&keyterm=Narasimha+Rao "));
        // No names: the request is as it was.
        let (deepgram, server) = stand_in("200 OK", REPLY);
        deepgram.listen("test-key", &sound("deepgram-no-terms"), Some("en"), &mut |_| {}).unwrap();
        assert!(!server.join().unwrap().contains("keyterm"));
    }

    #[test]
    fn a_refusal_that_names_the_key_terms_is_told_apart_so_that_the_request_is_sent_again_without_them() {
        let refused = |body: &'static str| {
            let (deepgram, server) = stand_in("400 Bad Request", body);
            let error = deepgram.send("test-key", &sound("deepgram-refused-terms"), Some("en"), &["Nvidia".to_string()], false, &mut |_| {}).unwrap_err();
            server.join().unwrap();
            refused_key_terms(&error)
        };
        assert!(refused(r#"{"err_code":"INVALID_QUERY_PARAMETER","err_msg":"keyterm is not supported for this model/language"}"#));
        assert!(!refused(r#"{"err_code":"INVALID_QUERY_PARAMETER","err_msg":"Bad Request: corrupt or unsupported data"}"#));
    }

    /// A look at what key terms do to the words of a few stretches of a recording, with the real service and the person's own key:
    /// `CLIPKIT_PROBE_AUDIO=<wav> CLIPKIT_PROBE_META=<yt-dlp json> CLIPKIT_PROBE_RANGES=<a-b,c-d> [CLIPKIT_PROBE_LANGUAGE=hi]
    /// CLIPKIT_PROBE_OUT=<file> [CLIPKIT_PROBE_EXTRA=<term,term>] cargo test -p clipkit-engine key_terms_probe -- --ignored --nocapture`. It writes, for each
    /// stretch, the words heard without and with the terms of the video's page, as JSON lines.
    #[test]
    #[ignore = "uses the real service: set CLIPKIT_PROBE_AUDIO"]
    fn key_terms_probe() {
        use std::io::Write;
        let audio = std::path::PathBuf::from(std::env::var("CLIPKIT_PROBE_AUDIO").unwrap());
        let meta: Value = serde_json::from_str(&std::fs::read_to_string(std::env::var("CLIPKIT_PROBE_META").unwrap()).unwrap()).unwrap();
        let info = crate::intake::ytdlp::parse_info(&meta, "https://www.youtube.com/watch?v=probe").unwrap();
        let mut terms = crate::speech::keyterms::from_info(&info);
        // Names that are not on the page, to see whether the service takes them up at all.
        terms.extend(std::env::var("CLIPKIT_PROBE_EXTRA").unwrap_or_default().split(',').filter(|term| !term.is_empty()).map(str::to_owned));
        let language = std::env::var("CLIPKIT_PROBE_LANGUAGE").unwrap_or_else(|_| "hi".into());
        let deepgram = Deepgram::at(services::find("deepgram").unwrap(), ADDRESS.into());
        let mut out = std::fs::File::create(std::env::var("CLIPKIT_PROBE_OUT").unwrap()).unwrap();
        writeln!(out, "{}", serde_json::json!({"terms": terms})).unwrap();
        for range in std::env::var("CLIPKIT_PROBE_RANGES").unwrap().split(',') {
            let (a, b) = range.split_once('-').unwrap();
            let range = (a.parse::<f64>().unwrap(), b.parse::<f64>().unwrap());
            let heard = |terms: &[String]| {
                deepgram.listen_for(terms);
                // "auto": the language is left for the service to find, as the app does for English.
                let words = if language == "auto" {
                    crate::paths::in_scratch_dir("probe", |workdir| {
                        let stretch = workdir.join("stretch.wav");
                        crate::intake::media::cut(&audio, range.0, range.1 - range.0, &stretch)?;
                        Ok(deepgram.hear(&stretch, None, &mut |_| {})?.words)
                    })
                    .unwrap()
                } else {
                    deepgram.hear_between(&audio, &language, range).unwrap()
                };
                words.iter().map(|word| word.text.clone()).collect::<Vec<_>>().join(" ")
            };
            let (without, with) = (heard(&[]), heard(&terms));
            writeln!(out, "{}", serde_json::json!({"range": [range.0, range.1], "without": without, "with": with})).unwrap();
        }
    }
}
