//! Deepgram: a cloud speech service, used with the user's own key.
//!
//! The audio is sent in one request and every word comes back with its start
//! and end time, in about a minute for a 2-hour recording.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;

use super::hindi;
use super::services::{with_upload_copy, Counted, ServiceSpec};
use super::speakers::{self, Voice};
use super::{ms, Heard, SpeechModel, Word};
use crate::intake::media;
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
}

impl Deepgram {
    pub fn connect(spec: &'static ServiceSpec) -> Box<dyn SpeechModel> {
        Box::new(Self {
            spec,
            address: ADDRESS.to_string(),
        })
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

    /// Sends one sound file and returns Deepgram's reply as it came.
    fn listen(
        &self,
        key: &str,
        audio: &Path,
        language: Option<&str>,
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
        request = match language {
            Some(hindi::HINDI) => request.query("language", MIXED),
            Some(language) => request.query("language", language),
            None => request.query("detect_language", "true"),
        };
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
            _ => return Problem::from_http(label, id, status, (!said.is_empty()).then_some(said)),
        };
        own.about(id).detail(format!("HTTP {status} {said}"))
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
        let (heard, voices) = self.parse(&reply, language)?;
        // The voices are kept next to the sound; not having them only costs the layouts a clue.
        if let Some(folder) = audio.parent() {
            if let Err(error) = speakers::save(folder, &voices) {
                tracing::warn!("the voices could not be saved: {error}");
            }
        }
        Ok(heard)
    }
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
            Deepgram {
                spec: services::find("deepgram").unwrap(),
                address,
            },
            server,
        )
    }

    /// Deepgram pointed at nothing at all.
    fn offline() -> Deepgram {
        Deepgram {
            spec: services::find("deepgram").unwrap(),
            address: "http://127.0.0.1:9".into(),
        }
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
                .starts_with("POST /v1/listen?model=nova-3&punctuate=true&diarize=true&detect_language=true "),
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
            .starts_with("POST /v1/listen?model=nova-3&punctuate=true&diarize=true&language=multi "));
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
            .starts_with("POST /v1/listen?model=nova-3&punctuate=true&diarize=true&language=en "));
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
}
