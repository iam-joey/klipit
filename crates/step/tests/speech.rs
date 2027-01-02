//! Which speech service the cloud's `transcript` step asks: Groq for English, Deepgram (every language at once) for Hindi
//! and Hinglish, and Deepgram again when a language left to be detected turns out to be Hindi. The words are always saved in
//! Roman letters. Both services are stand-ins on this computer: nothing is sent or paid for.

#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

const ENGLISH: [&str; 8] = [
    "today", "we", "talk", "about", "saving", "money", "every", "month",
];
const HINGLISH: [&str; 9] = ["तो", "आज", "हम", "money", "के", "बारे", "में", "बात", "करेंगे।"];
/// The same sound as a model says it that was told, or found, that it is English or Urdu.
const HINDI_HEARD_AS_ENGLISH: [&str; 8] =
    ["toh", "aaj", "hum", "paisa", "ke", "bare", "mein", "hai"];
const SECONDS: usize = 40;

/// The times and words of `words` said for `SECONDS`, each time round starting one word later: a phrase said again straight
/// after itself is what a model that got stuck writes, and would be listened to again.
fn said(words: &'static [&'static str]) -> impl Iterator<Item = (&'static str, f64, f64)> {
    (0..SECONDS * 2 - 1).map(|at| {
        (
            words[(at + at / words.len()) % words.len()],
            at as f64 * 0.5,
            at as f64 * 0.5 + 0.4,
        )
    })
}

/// What the stand-ins answer and what they were asked.
struct Services {
    /// The language Groq says it heard, and its words.
    groq: (&'static str, &'static [&'static str]),
    /// What Deepgram hears, request by request; the last for every request after it.
    deepgram: Vec<&'static [&'static str]>,
    asked: Mutex<Vec<String>>,
}

impl Services {
    fn reply(&self, path: &str) -> Value {
        if path.ends_with("/audio/transcriptions") {
            let (language, words) = self.groq;
            let all: Vec<_> = said(words).collect();
            return json!({
                "language": language,
                "text": all.iter().map(|(word, _, _)| *word).collect::<Vec<_>>().join(" "),
                "words": all.iter().map(|(word, start, end)| json!({ "word": word, "start": start, "end": end })).collect::<Vec<_>>(),
                "segments": [{ "end": SECONDS, "avg_logprob": -0.1, "no_speech_prob": 0.0 }],
            });
        }
        if path.starts_with("/v1/listen") {
            let earlier = self
                .asked
                .lock()
                .unwrap()
                .iter()
                .filter(|asked| asked.starts_with("/v1/listen"))
                .count();
            let words = self.deepgram[(earlier - 1).min(self.deepgram.len() - 1)];
            let words: Vec<_> = said(words).map(|(word, start, end)| json!({ "word": word, "punctuated_word": word, "start": start, "end": end, "confidence": 0.95 })).collect();
            return json!({ "metadata": { "duration": SECONDS }, "results": { "channels": [{ "detected_language": "en", "alternatives": [{ "words": words }] }] } });
        }
        // The key being checked.
        json!({})
    }

    /// Serves both on one address until the test ends.
    fn serve(self: &Arc<Self>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let services = self.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let services = services.clone();
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let (mut first, mut line, mut length) = (String::new(), String::new(), 0);
                    reader.read_line(&mut first).unwrap();
                    while reader.read_line(&mut line).unwrap() > 2 {
                        if let Some(value) =
                            line.to_ascii_lowercase().strip_prefix("content-length:")
                        {
                            length = value.trim().parse().unwrap();
                        }
                        line.clear();
                    }
                    std::io::copy(&mut reader.take(length), &mut std::io::sink()).unwrap();
                    let path = first.split(' ').nth(1).unwrap_or_default().to_string();
                    services.asked.lock().unwrap().push(path.clone());
                    let body = services.reply(&path).to_string();
                    let mut stream = stream;
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                });
            }
        });
        address
    }
}

struct Heard {
    answer: Value,
    /// The saved transcript's words, joined.
    words: String,
    groq: usize,
    deepgram: Vec<String>,
}

/// Runs `transcript` for a job that asks for `language`, against services that answer as given.
fn transcribe(
    name: &str,
    language: &str,
    groq: (&'static str, &'static [&'static str]),
    deepgram: Vec<&'static [&'static str]>,
) -> Heard {
    let root: PathBuf =
        clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-speech-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    let job = root.join("bucket/u/u1/j/j1");
    std::fs::create_dir_all(&job).unwrap();
    let record = json!({
        "audio": "audio.m4a",
        "info": { "key": "upload-j1", "kind": "file", "origin": "upload", "title": "A talk", "channel": null, "duration": SECONDS,
                  "width": 1280, "height": 720, "fps": 30.0, "chapters": [], "has_captions": false, "language": null },
    });
    std::fs::write(job.join("video.json"), record.to_string()).unwrap();
    let sound = format!("sine=frequency=300:duration={SECONDS}");
    let made = Command::new("ffmpeg")
        .args([
            "-v", "error", "-y", "-f", "lavfi", "-i", &sound, "-c:a", "aac", "-f", "mp4",
        ])
        .arg(job.join("audio"))
        .status();
    assert!(made.expect("ffmpeg is needed for this test").success());

    let services = Arc::new(Services {
        groq,
        deepgram,
        asked: Mutex::new(Vec::new()),
    });
    let address = services.serve();
    let input = json!({ "job": { "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "options": { "language": language },
                                 "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" } } });
    let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
    command
        .arg("transcript")
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default());
    command.env(
        "CLIPKIT_STEP_STORE",
        format!("fs:{}", root.join("bucket").display()),
    );
    command
        .env("CLIPKIT_GROQ_API_KEY", "made-up")
        .env("CLIPKIT_DEEPGRAM_API_KEY", "made-up");
    command
        .env("CLIPKIT_GROQ_BASE_URL", &address)
        .env("CLIPKIT_DEEPGRAM_BASE_URL", &address);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
    let saved = std::fs::read_to_string(job.join("transcript.json"))
        .unwrap_or_else(|_| panic!("no transcript: {answer}"));
    let saved: Value = serde_json::from_str(&saved).unwrap();
    let words = saved["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word["text"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join(" ");
    let asked = services.asked.lock().unwrap().clone();
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        !saved
            .to_string()
            .chars()
            .any(|letter| ('\u{0900}'..='\u{097F}').contains(&letter)),
        "Devanagari was saved: {saved}"
    );
    Heard {
        answer,
        words,
        groq: asked
            .iter()
            .filter(|path| path.ends_with("/audio/transcriptions"))
            .count(),
        deepgram: asked
            .into_iter()
            .filter(|path| path.starts_with("/v1/listen"))
            .collect(),
    }
}

/// Every request to Deepgram asks for all the languages at once, never for one and never to detect it.
fn mixed(deepgram: &[String]) -> bool {
    deepgram
        .iter()
        .all(|path| path.contains("language=multi") && !path.contains("detect_language"))
}

#[test]
fn english_is_transcribed_by_groq() {
    let heard = transcribe("english", "auto", ("english", &ENGLISH), vec![&ENGLISH]);
    assert_eq!(
        (heard.answer["language"].as_str(), heard.groq),
        (Some("en"), 1),
        "{}",
        heard.answer
    );
    assert!(heard.words.starts_with("today we talk about"));
    // Deepgram is asked only for the short listen that looks for Hindi among the English.
    assert!(
        mixed(&heard.deepgram) && heard.deepgram.len() == 1,
        "{:?}",
        heard.deepgram
    );
}

#[test]
fn hinglish_is_found_by_a_short_listen_and_transcribed_by_deepgram() {
    let heard = transcribe("hinglish", "auto", ("english", &ENGLISH), vec![&HINGLISH]);
    assert_eq!(
        (heard.answer["language"].as_str(), heard.groq),
        (Some("hi"), 0),
        "{}",
        heard.answer
    );
    assert!(
        heard
            .words
            .starts_with("toh aaj hum money ke baare mein baat karenge."),
        "{}",
        heard.words
    );
    // The short listen, then the whole.
    assert!(
        mixed(&heard.deepgram) && heard.deepgram.len() == 2,
        "{:?}",
        heard.deepgram
    );
}

#[test]
fn hindi_the_short_listen_missed_is_heard_again_by_deepgram() {
    // The first listen hears only English; then the whole sound is taken by Groq for Urdu, or as Hindi words in Roman letters.
    for (name, said) in [("urdu", "urdu"), ("roman", "english")] {
        let heard = transcribe(
            name,
            "auto",
            (said, &HINDI_HEARD_AS_ENGLISH),
            vec![&ENGLISH, &HINGLISH],
        );
        assert_eq!(
            (heard.answer["language"].as_str(), heard.groq),
            (Some("hi"), 1),
            "{name}: {}",
            heard.answer
        );
        assert!(
            heard.words.starts_with("toh aaj hum money"),
            "{name}: {}",
            heard.words
        );
        assert!(
            mixed(&heard.deepgram) && heard.deepgram.len() == 2,
            "{name}: {:?}",
            heard.deepgram
        );
    }
}

#[test]
fn a_language_the_person_chose_is_not_detected() {
    let hindi = transcribe("chose-hindi", "hi", ("english", &ENGLISH), vec![&HINGLISH]);
    assert_eq!(
        (
            hindi.answer["language"].as_str(),
            hindi.groq,
            hindi.deepgram.len()
        ),
        (Some("hi"), 0, 1),
        "{}",
        hindi.answer
    );
    assert!(mixed(&hindi.deepgram) && hindi.words.starts_with("toh aaj hum"));
    let english = transcribe(
        "chose-english",
        "en",
        ("english", &ENGLISH),
        vec![&HINGLISH],
    );
    assert_eq!(
        (
            english.answer["language"].as_str(),
            english.groq,
            english.deepgram.len()
        ),
        (Some("en"), 1, 0),
        "{}",
        english.answer
    );
}
