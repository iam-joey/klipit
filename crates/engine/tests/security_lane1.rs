//! Security review of the AI and speech work (SECURITY-REVIEW-lane1.md). Each test states what must hold; it fails until the
//! finding it names is fixed. Nothing leaves this computer: models are stand-ins and the speech service is a local listener.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use clipkit_engine::model::prices::{self, Usage};
use clipkit_engine::model::{AskOptions, ModelProvider, ProviderStatus};
use clipkit_engine::picks::usage::Meter;
use clipkit_engine::speech;
use serde_json::{json, Value};

/// The environment belongs to the whole process: one test at a time.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A model whose every request costs `usd` and takes a moment.
struct Dear {
    usd: f64,
    sent: AtomicUsize,
}

impl ModelProvider for Dear {
    fn id(&self) -> &str {
        "dear"
    }
    fn label(&self) -> &str {
        "Dear"
    }
    fn status(&self) -> ProviderStatus {
        ProviderStatus { id: "dear".into(), label: "Dear".into(), installed: true, signed_in: true, path: None, version: None, plan: None, problem: None }
    }
    fn ask_json(&self, _: &str, _: &Value, _: &AskOptions) -> anyhow::Result<Value> {
        self.sent.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(200));
        prices::report_usage(Usage { cost_usd: Some(self.usd), ..Usage::default() });
        Ok(json!({}))
    }
}

fn ask(meter: &Meter, model: &Dear) -> bool {
    meter.step(model, "step").ask_json("question", &json!({}), &AskOptions::default()).is_ok()
}

#[test]
fn m1_requests_sent_side_by_side_do_not_pass_the_ceiling() {
    let _alone = alone();
    std::env::set_var("CLIPKIT_JOB_MAX_USD", "1.0");
    let (meter, model) = (Meter::default(), Dear { usd: 0.6, sent: AtomicUsize::new(0) });
    // As the first pass does: eight windows at once.
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| ask(&meter, &model));
        }
    });
    std::env::remove_var("CLIPKIT_JOB_MAX_USD");
    let sent = model.sent.load(Ordering::SeqCst);
    assert!(sent <= 2, "{sent} requests of $0.60 each were sent under a ceiling of $1");
}

#[test]
fn m1_the_ceiling_is_the_jobs_not_each_steps() {
    let _alone = alone();
    std::env::set_var("CLIPKIT_JOB_MAX_USD", "1.0");
    let model = Dear { usd: 0.6, sent: AtomicUsize::new(0) };
    let picking = Meter::default();
    assert!(ask(&picking, &model) && ask(&picking, &model));
    assert!(!ask(&picking, &model), "the ceiling holds within one step");
    // Captions, proofreading and romanising each make a meter of their own for the same video.
    let captions = Meter::default();
    let sent = ask(&captions, &model);
    std::env::remove_var("CLIPKIT_JOB_MAX_USD");
    assert!(!sent, "the next step of the same job may spend the whole ceiling again");
}

/// A speech service on this computer that says it heard `language`.
fn speech_service(language: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            std::io::copy(&mut reader.take(length), &mut std::io::sink()).unwrap();
            let body = json!({"language": language, "text": "Hej.", "words": [{"word": "Hej", "start": 0.5, "end": 0.9}],
                "segments": [{"start": 0.0, "end": 1.0, "avg_logprob": -0.2, "no_speech_prob": 0.01}]})
            .to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    address
}

#[test]
fn l1_a_language_outside_the_short_list_is_still_given_as_its_code() {
    let _alone = alone();
    let folder = std::env::temp_dir().join(format!("clipkit-review-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    // No keychain, no real key, and no address but this computer's.
    std::env::set_var("CLIPKIT_HOME", folder.join("home"));
    std::env::set_var("CLIPKIT_SECRET_STORE", "env");
    for name in ["DEEPGRAM_API_KEY", "CLIPKIT_DEEPGRAM_API_KEY", "CLIPKIT_SECRET_DEEPGRAM", "CLIPKIT_GROQ_API_KEY", "CLIPKIT_SECRET_GROQ"] {
        std::env::remove_var(name);
    }
    std::env::set_var("GROQ_API_KEY", "not-a-key");
    std::env::set_var("CLIPKIT_GROQ_BASE_URL", speech_service("Swedish"));
    std::env::set_var("CLIPKIT_DEEPGRAM_BASE_URL", "http://127.0.0.1:9");

    // Two seconds of quiet noise as a WAV file.
    let samples: Vec<u8> = (0..32_000u32).flat_map(|at| (((at * 7919 % 401) as i16) - 200).to_le_bytes()).collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + samples.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for part in [&16u32.to_le_bytes()[..], &1u16.to_le_bytes(), &1u16.to_le_bytes(), &16_000u32.to_le_bytes(), &32_000u32.to_le_bytes(), &2u16.to_le_bytes(), &16u16.to_le_bytes()] {
        wav.extend_from_slice(part);
    }
    wav.extend(b"data");
    wav.extend((samples.len() as u32).to_le_bytes());
    wav.extend(samples);
    let audio = folder.join("speech.wav");
    std::fs::write(&audio, wav).unwrap();

    let heard = speech::open("groq").unwrap().hear(&audio, None, &mut |_| {});
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(heard.unwrap().language, "sv", "the name is sent back to the service as `language` when a piece is heard again, which it refuses");
}
