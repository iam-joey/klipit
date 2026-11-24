// songrec-lite: identify a song from an audio file with SongRec's fingerprinting (see Cargo.toml).
use rand::prelude::IndexedRandom;
use std::path::Path;
use std::time::SystemTime;

mod core;
mod plugins;

use core::fingerprinting::algorithm::SignatureGenerator;
use core::fingerprinting::user_agent::USER_AGENTS;

fn main() {
    let Some(file) = std::env::args().nth(1) else { eprintln!("usage: songrec-lite <audio file>"); std::process::exit(2) };
    let sig = match SignatureGenerator::make_signature_from_file(Path::new(&file)) {
        Ok(s) => s,
        Err(e) => { println!("{}", serde_json::json!({"status": "error", "error": format!("fingerprint: {e}")})); return }
    };
    let ts = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as u64;
    let body = serde_json::json!({
        "geolocation": {"altitude": 300, "latitude": 45, "longitude": 2},
        "signature": {"samplems": (sig.number_samples as f32 / sig.sample_rate_hz as f32 * 1000.) as u32, "timestamp": ts, "uri": sig.encode_to_uri().unwrap()},
        "timestamp": ts, "timezone": "Europe/Paris"
    });
    let url = format!(
        "https://amp.shazam.com/discovery/v5/en/US/android/-/tag/{}/{}?sync=true&webv3=true&sampling=true&connected=&shazamapiversion=v3&sharehub=true&video=v3",
        uuid::Uuid::new_v4().hyphenated().to_string().to_uppercase(), uuid::Uuid::new_v4().hyphenated());
    let ua = USER_AGENTS.choose(&mut rand::rng()).unwrap();
    let resp = ureq::post(&url).set("User-Agent", ua).set("Content-Language", "en_US").send_json(body);
    let out = match resp {
        Ok(r) => match r.into_json::<serde_json::Value>() {
            Ok(j) => match (j["track"]["title"].as_str(), j["track"]["subtitle"].as_str()) {
                (Some(t), Some(a)) => serde_json::json!({"status": "match", "title": t, "artist": a, "key": j["track"]["key"], "genre": j["track"]["genres"]["primary"], "url": j["track"]["url"], "shazam_matches": j["matches"].as_array().map(|m| m.len())}),
                _ => serde_json::json!({"status": "no_match"}),
            },
            Err(e) => serde_json::json!({"status": "error", "error": format!("reply: {e}")}),
        },
        Err(ureq::Error::Status(429, _)) => serde_json::json!({"status": "rate_limited"}),
        Err(e) => serde_json::json!({"status": "error", "error": e.to_string()}),
    };
    println!("{out}");
}
