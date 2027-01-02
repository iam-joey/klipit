//! B-roll, with a model that says what it is told and stock services on this computer. No key and no outside call.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};

use super::*;
use crate::model::ProviderStatus;
use crate::process::{scratch, serve_once};

struct Model(Value);

impl ModelProvider for Model {
    fn id(&self) -> &str {
        "openrouter"
    }
    fn label(&self) -> &str {
        "The test model"
    }
    fn status(&self) -> ProviderStatus {
        ProviderStatus { installed: true, signed_in: true, ..ProviderStatus::missing(self) }
    }
    fn ask_json(&self, _prompt: &str, _schema: &Value, _options: &AskOptions) -> Result<Value> {
        Ok(self.0.clone())
    }
}

/// Finds the same videos whatever is asked, and keeps what was asked.
struct Shelf(Vec<Found>, std::sync::Arc<Mutex<Vec<String>>>);

impl Stock for Shelf {
    fn name(&self) -> &'static str {
        "pixabay"
    }
    fn search(&self, query: &str, _frame: (u32, u32)) -> Result<Vec<Found>> {
        self.1.lock().unwrap().push(query.to_string());
        Ok(self.0.clone())
    }
}

fn work() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    scratch(&format!("broll-{}", NEXT.fetch_add(1, Ordering::SeqCst)))
}

fn found(id: u64, words: &str, duration: f64, files: &[(&str, u32, u32)]) -> Found {
    let files = files.iter().map(|(url, width, height)| File { url: url.to_string(), width: *width, height: *height, size: 0 }).collect();
    Found { source: "pixabay".into(), id, page: format!("https://pixabay.com/videos/id-{id}/"), author: "someone".into(), duration, words: words.into(), files }
}

const TALL: (u32, u32) = (1080, 1920);

/// A word every half second for `seconds`, the video one segment.
fn said(seconds: f64) -> Vec<Spoken<'static>> {
    (0..(seconds * 2.0) as usize).map(|n| Spoken { text: "word", at: n as f64 * 0.5, end: n as f64 * 0.5 + 0.4, src: 100.0 + n as f64 * 0.5, asset: "main", segment: "s1", segment_end: seconds }).collect()
}

fn pick(from: usize, to: usize) -> Pick {
    Pick { from, to, query: "a lion".into() }
}

#[test]
fn inserts_keep_the_speaker_at_both_ends_and_between_them_and_start_and_end_on_words() {
    let words = said(30.0);
    // Word 1 is the hook, word 9 starts at 4.0 s, word 12 is too near it, word 21 runs long, word 59 is in the tail.
    let moments = place(&words, HOOK, 30.0, &[], &[pick(21, 40), pick(1, 2), pick(9, 10), pick(12, 13), pick(59, 60)]);
    let shown: Vec<(f64, f64)> = moments.iter().map(|moment| (moment.at, (moment.seconds * 10.0).round() / 10.0)).collect();
    assert_eq!(shown, [(4.0, 1.2), (10.0, 2.9)]);
    assert_eq!((moments[0].src, moments[0].query.as_str()), (104.0, "lion"));
    // Never more than a third of the video, nor one for less than every five seconds, nor over what is there already.
    let many: Vec<Pick> = (0..12).map(|n| pick(5 + n * 9, 10 + n * 9)).collect();
    let moments = place(&said(60.0), HOOK, 60.0, &[], &many);
    assert!(moments.len() <= 8 && moments.iter().map(|moment| moment.seconds).sum::<f64>() <= 21.0, "{moments:?}");
    assert!(place(&words, HOOK, 30.0, &[(3.0, 6.0)], &[pick(9, 10)]).is_empty());
    assert!(place(&words, HOOK, 30.0, &[], &[pick(0, 3), pick(7, 3), pick(9, 999), Pick { from: 9, to: 10, query: " .:/ ".into() }]).is_empty());
}

#[test]
fn only_a_few_plain_words_are_searched_for() {
    assert_eq!(query("A Lion, hunting! in the savanna at dawn").as_deref(), Some("lion hunting savanna dawn"));
    assert_eq!(query("a man with a very big brown dog in the park").as_deref(), Some("man big brown dog park"));
    assert_eq!(query("of the and"), None);
    assert_eq!(query("https://evil.example/?k=1").as_deref(), Some("https evil example k 1"));
    assert_eq!(query("<>\u{202E}"), None);
    assert_eq!(query(&"x".repeat(60)), None);
}

#[test]
fn a_video_shows_a_search_only_when_every_telling_word_of_it_is_said() {
    let shows = |asked: &str, said: &str| shows(asked, said).1;
    // Filler words match nothing.
    assert!(!shows("woman with the camera", "the man with the dog"));
    assert!(!shows("woman with the camera", "woman with the dog"));
    assert!(!shows("woman with the camera", "man holding a camera"));
    assert!(shows("woman with the camera", "a woman holds her camera outside"));
    // One wide word describes no particular picture; one particular word does.
    for wide in ["people", "a person", "the man", "women", "some things"] {
        assert!(!particular(wide) && !shows(wide, "people, person, man, women, things"), "{wide}");
    }
    assert!(shows("a lion", "lions, savanna") && shows("cities", "city skyline") && shows("boxes", "a box"));
    assert!(shows("old people", "old people walking") && !shows("old people", "people walking"));
    // The main thing alone is not the other, and letters in common are not a word.
    assert!(!shows("coffee cup", "coffee beans") && !shows("car", "woman caring for plants") && !shows("plan", "planes"));
}

#[test]
fn a_video_is_only_fetched_from_the_stock_file_hosts() {
    let allowed = Allowed::stock();
    assert!(allowed.permits("https://cdn.pixabay.com/video/2024/01/1-1_large.mp4"));
    assert!(allowed.permits("https://videos.pexels.com/video-files/1/1.mp4?x=1"));
    for url in [
        "http://cdn.pixabay.com/video/a.mp4",
        "https://cdn.pixabay.com.evil.com/a.mp4",
        "https://evil.com/cdn.pixabay.com/a.mp4",
        "https://cdn.pixabay.com@evil.com/a.mp4",
        "https://evil.com\\@cdn.pixabay.com/a.mp4",
        "https://cdn.pixabay.com:8443/a.mp4",
        "https://CDN.pixabay.com./a.mp4",
        "https://cdn.pixabay.com",
        "https://169.254.169.254/latest",
        "file:///etc/passwd",
    ] {
        assert!(!allowed.permits(url), "{url}");
    }
}

/// A short tall video.
fn footage() -> Vec<u8> {
    static MADE: Mutex<Option<Vec<u8>>> = Mutex::new(None);
    let mut made = MADE.lock().unwrap();
    made.get_or_insert_with(|| {
        let path = scratch("broll-footage").join("footage.mp4");
        let status = Command::new(crate::intake::media::tool("ffmpeg").unwrap())
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=720x1280:rate=10:duration=5", "-c:v", "mpeg4", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        std::fs::read(path).unwrap()
    })
    .clone()
}

fn reply(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let mut reply = format!("HTTP/1.1 {status}\r\n{headers}Connection: close\r\n\r\n").into_bytes();
    reply.extend_from_slice(body);
    reply
}

fn mp4(body: &[u8]) -> Vec<u8> {
    reply("200 OK", &format!("Content-Type: video/mp4\r\nContent-Length: {}\r\n", body.len()), body)
}

/// A file host that answers once with `answer`, and what became of downloading from it.
fn fetched(answer: Vec<u8>) -> (Result<crate::intake::media::Probe>, PathBuf) {
    let (address, server) = serve_once(move |_| answer);
    let dest = work().join("broll/one.mp4");
    let done = fetch::video(&format!("{address}/one.mp4"), &Allowed::test(&address), &dest, &Cancel::default());
    server.join().unwrap();
    (done, dest)
}

#[test]
fn a_download_is_kept_only_when_it_is_a_video_of_a_sane_size_from_an_allowed_place() {
    let (done, dest) = fetched(mp4(&footage()));
    let probe = done.unwrap();
    assert_eq!((probe.width, probe.height, probe.duration.round()), (720, 1280, 5.0));
    assert!(dest.exists());
    let refused = [
        reply("302 Found", "Location: http://169.254.169.254/latest\r\nContent-Length: 0\r\n", b""),
        reply("404 Not Found", "Content-Length: 0\r\n", b""),
        reply("200 OK", "Content-Type: text/html\r\nContent-Length: 2\r\n", b"hi"),
        reply("200 OK", "Content-Type: video/mp4\r\nContent-Length: 999999999999\r\n", b"hi"),
        reply("200 OK", "Content-Type: video/mp4\r\nContent-Length: 5000\r\n", &footage()[..100]),
        // A list of other things to open, said to be a video.
        mp4(b"#EXTM3U\n#EXTINF:1,\nhttp://169.254.169.254/\n"),
        mp4(b"\0\0\0\x18ftypisom nothing else here"),
    ];
    for answer in refused {
        let (done, dest) = fetched(answer);
        assert!(done.is_err() && !dest.exists() && !crate::paths::partial(&dest).exists(), "{done:?}");
    }
}

#[test]
fn the_tall_video_that_says_what_was_asked_comes_first_and_a_size_is_taken_that_fills_the_frame() {
    let cdn = "https://cdn.pixabay.com/video/a.mp4";
    let allowed = Allowed::stock();
    let shelf = [
        found(1, "clouds, sky", 20.0, &[(cdn, 3840, 2160)]),
        found(2, "lion, savanna", 20.0, &[(cdn, 3840, 2160), (cdn, 1920, 1080), (cdn, 960, 540)]),
        found(3, "lion", 2.0, &[(cdn, 1080, 1920)]),
        found(4, "lion cub", 20.0, &[("https://evil.com/a.mp4", 1080, 1920)]),
        found(5, "a lion", 20.0, &[(cdn, 640, 360)]),
        found(6, "lion", 20.0, &[(cdn, 1080, 1920), (cdn, 2160, 3840), (cdn, 540, 960)]),
    ];
    let used = BTreeSet::new();
    let ranked: Vec<(u64, u32)> = stock::rank(&shelf, "lion", 2.0, TALL, &used, &allowed).iter().map(|(one, file)| (one.id, file.height)).collect();
    // Too short, on another host and too small are left out.
    assert_eq!(ranked, [(6, 1920), (2, 2160), (1, 2160)]);
    assert!(stock::rank(&shelf, "lion", 2.0, TALL, &BTreeSet::from([("pixabay".to_string(), 6)]), &allowed).iter().all(|(one, _)| one.id != 6));
}

#[test]
fn the_services_answers_are_read_and_a_key_is_never_said_back() {
    let pexels = json!({"videos": [{"id": 7, "url": "https://www.pexels.com/video/a-lion-walking-7/", "duration": 12, "user": {"name": "Ann\u{202E}"},
        "video_files": [{"link": "https://videos.pexels.com/7.mp4", "width": 1080, "height": 1920, "file_type": "video/mp4"}, {"link": "https://videos.pexels.com/7.m3u8", "width": null, "height": null, "file_type": "video/x-mpegURL"}]}]});
    let pixabay = json!({"hits": [{"id": 8, "pageURL": "javascript:alert(1)", "duration": 9, "user": "Bo", "tags": "lion, grass",
        "videos": {"large": {"url": "", "width": 0, "height": 0, "size": 0}, "medium": {"url": "https://cdn.pixabay.com/video/8.mp4", "width": 1920, "height": 1080, "size": 1000}}}]});
    let serve = |status: &'static str, body: String| serve_once(move |_| reply(status, &format!("Content-Type: application/json\r\nContent-Length: {}\r\n", body.len()), body.as_bytes()));

    let (base, server) = serve("200 OK", pexels.to_string());
    let one = Pexels { key: "pexels-secret".into(), base }.search("lion walking", TALL).unwrap().remove(0);
    assert!(server.join().unwrap().contains("Authorization: pexels-secret"));
    assert_eq!((one.id, one.author.as_str(), one.files.len(), one.words.trim()), (7, "Ann", 1, "a lion walking 7"));

    let (base, server) = serve("200 OK", pixabay.to_string());
    let one = Pixabay { key: "pixabay-secret".into(), base }.search("lion", TALL).unwrap().remove(0);
    let request = server.join().unwrap();
    assert!(request.starts_with("GET /api/videos/?key=pixabay-secret&q=lion&safesearch=true"), "{request}");
    assert_eq!((one.id, one.page.as_str(), one.files.len()), (8, "", 1));

    let (base, server) = serve("429 Too Many Requests", String::new());
    let error = Pixabay { key: "pixabay-secret".into(), base }.search("lion", TALL).unwrap_err();
    server.join().unwrap();
    assert_eq!(Problem::of(&error).code, Code::Busy);
    assert!(!format!("{error:?} {:?}", Problem::of(&error).detail).contains("secret"));
}

#[test]
fn a_search_is_asked_once_a_day() {
    let asked = std::sync::Arc::new(Mutex::new(Vec::new()));
    let shelf = Shelf(vec![found(1, "lion", 9.0, &[])], asked.clone());
    let cache = work();
    for _ in 0..2 {
        assert_eq!(stock::search(&shelf, "lion", TALL, &cache).unwrap()[0].id, 1);
    }
    assert_eq!(asked.lock().unwrap().len(), 1);
}

fn packages() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages")
}

/// `packages/editdoc` has to take the patch; all the export lacks afterwards is drawing the overlays.
fn accepted(doc: &Value, patch: &Value) -> Value {
    let script = format!(
        "import {{ applyPatch, toClipFile }} from {index};\n\
         let text = ''; for await (const part of process.stdin) text += part;\n\
         const [doc, patch] = JSON.parse(text);\n\
         const asset = doc.assets[doc.video.segments[doc.video.order[0]].asset];\n\
         const source = {{ key: 'k', origin: 'o', title: 't', language: 'en', transcript: 'm', width: asset.width, height: asset.height, duration: asset.duration, track: () => 'song' }};\n\
         const made = applyPatch(doc, patch, {{ reorder: true }});\n\
         const before = toClipFile(doc, source).unsupported;\n\
         console.log(JSON.stringify(made.ok ? toClipFile(made.doc, source).unsupported.filter((one) => !before.includes(one)) : made.errors));",
        index = json!(format!("file://{}", packages().canonicalize().unwrap().join("editdoc/src/index.ts").display())),
    );
    let mut node = Command::new("node").args(["--input-type=module", "-e", &script]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("Node runs packages/editdoc");
    node.stdin.take().unwrap().write_all(json!([doc, patch]).to_string().as_bytes()).unwrap();
    let out = node.wait_with_output().unwrap();
    assert!(out.status.success(), "Node could not run packages/editdoc");
    serde_json::from_slice(&out.stdout).unwrap()
}

fn talk() -> Value {
    serde_json::from_str(&std::fs::read_to_string(packages().join("editdoc/test/fixtures/podcast-clip.json")).unwrap()).unwrap()
}

fn sources<'a>(folder: &'a Path, cache: &'a Path, stocks: &'a [Box<dyn Stock>], allowed: &'a Allowed, cancel: &'a Cancel) -> Sources<'a> {
    Sources { folder, cache, stocks, gallery: &[], allowed, cancel, opening: HOOK, strict: false }
}

fn kept(id: u64, words: &str, duration: f64, (width, height): (u32, u32)) -> Held {
    Held { source: "pixabay".into(), id, hash: format!("{id:064x}"), page: format!("https://pixabay.com/videos/id-{id}/"), author: "Bo".into(), words: words.into(), duration, width, height, fps: 25.0 }
}

#[test]
fn a_moment_the_model_names_becomes_a_video_on_the_clip() {
    let doc = talk();
    let read = Doc::read(&doc, None).unwrap();
    let words = read.spoken();
    let (duration, _) = read.covered();
    // The example already has a picture over it from about 6 to 8 s.
    let first = 1 + words.iter().position(|word| word.at >= 10.5 && word.at + 3.0 < (duration - TAIL).min(word.segment_end)).expect("the example has a word to put it on");

    let (address, server) = serve_once(|_| mp4(&footage()));
    let asked = std::sync::Arc::new(Mutex::new(Vec::new()));
    let stocks: Vec<Box<dyn Stock>> = vec![Box::new(Shelf(vec![found(42, "lion", 5.0, &[(&format!("{address}/42.mp4"), 1080, 1920)])], asked.clone()))];
    let (folder, cache, allowed, cancel) = (work(), work(), Allowed::test(&address), Cancel::default());
    let model = Model(json!({"moments": [{"from": first, "to": first + 1, "query": "Lion, walking"}]}));
    let added = add(&sources(&folder, &cache, &stocks, &allowed, &cancel), &doc, Some("en"), || Ok(Box::new(model))).unwrap();

    // Asserted before the server is waited for: with nothing added it would never be asked.
    assert_eq!((added.summary.as_str(), added.asked), ("Added 1 b-roll insert.", 1));
    server.join().unwrap();
    assert_eq!(*asked.lock().unwrap(), ["lion walking"]);
    let asset = &added.patch["assets"]["broll_pixabay_42"];
    assert_eq!((&asset["kind"], &asset["width"], &asset["height"]), (&json!("video"), &json!(720), &json!(1280)));
    let overlay = &added.patch["overlays"]["broll1"];
    let length = overlay["to"]["src"].as_f64().unwrap() - overlay["from"]["src"].as_f64().unwrap();
    assert!((SHORTEST - 0.01..=LONGEST + 0.01).contains(&length), "{overlay}");
    assert_eq!((&overlay["volume"], &overlay["asset"]), (&json!(0), &json!("broll_pixabay_42")));
    assert_eq!(added.clips[0].page, "https://pixabay.com/videos/id-42/");
    assert!(matches!(&added.clips[0].footage, Footage::Fetched(file) if file.exists()));
    assert_eq!(accepted(&doc, &added.patch), json!(["overlays.broll1"]));
}

#[test]
fn nothing_is_added_when_no_footage_fits_and_nothing_is_asked_without_a_service() {
    let doc = talk();
    let (folder, cache, allowed, cancel) = (work(), work(), Allowed::stock(), Cancel::default());
    let empty: Vec<Box<dyn Stock>> = vec![Box::new(Shelf(Vec::new(), Default::default()))];
    let model = Model(json!({"moments": [{"from": 8, "to": 9, "query": "lion"}]}));
    let added = add(&sources(&folder, &cache, &empty, &allowed, &cancel), &doc, None, || Ok(Box::new(model))).unwrap();
    assert_eq!(added.patch, json!({}));
    let error = add(&sources(&folder, &cache, &[], &allowed, &cancel), &doc, None, || panic!("a model was asked")).unwrap_err();
    assert_eq!(Problem::of(&error).code, Code::NoKey);
}

#[test]
fn a_video_the_gallery_holds_is_used_without_asking_a_service() {
    let newest_first = [
        kept(1, "clouds, sky", 9.0, (1080, 1920)),
        kept(2, "lion, grass", 1.0, (1080, 1920)),
        kept(3, "a lion walking", 9.0, (1920, 1080)),
        kept(4, "lion walking, savanna", 9.0, (1080, 1920)),
        kept(5, "lion walking", 9.0, (1080, 1920)),
        Held { hash: "../../u/other".into(), ..kept(6, "lion walking", 9.0, (1080, 1920)) },
    ];
    let none = BTreeSet::new();
    let chosen = |query: &str, used: &BTreeSet<(String, u64)>| held(&newest_first, query, 2.0, used, TALL).map(|one| one.id);
    // Tall before wide, the newest of equals; too short, a hash that is not one and another subject are left out.
    assert_eq!(chosen("lion walking", &none), Some(4));
    assert_eq!(chosen("lion walking", &BTreeSet::from([("pixabay".to_string(), 4), ("pixabay".to_string(), 5)])), Some(3));
    assert_eq!(chosen("a red car", &none), None);
    assert_eq!(chosen("lion roaring loudly", &none), None);

    let doc = talk();
    let read = Doc::read(&doc, None).unwrap();
    let words = read.spoken();
    let (duration, _) = read.covered();
    let first = 1 + words.iter().position(|word| word.at >= 10.5 && word.at + 3.0 < (duration - TAIL).min(word.segment_end)).unwrap();
    let (folder, cache, allowed, cancel) = (work(), work(), Allowed::stock(), Cancel::default());
    let model = Model(json!({"moments": [{"from": first, "to": first + 1, "query": "lion walking"}]}));
    // No service at all: the gallery is enough.
    let from = Sources { gallery: &newest_first, ..sources(&folder, &cache, &[], &allowed, &cancel) };
    let added = add(&from, &doc, Some("en"), || Ok(Box::new(model))).unwrap();
    assert_eq!(added.clips[0].footage, Footage::Gallery(format!("{:064x}", 4)));
    assert_eq!(added.patch["overlays"]["broll1"]["asset"], json!("broll_pixabay_4"));
    assert_eq!(accepted(&doc, &added.patch), json!(["overlays.broll1"]));
}

#[test]
fn a_video_nobody_looks_at_first_keeps_its_opening_and_takes_only_footage_that_says_it_shows_the_thing() {
    let doc = talk();
    let read = Doc::read(&doc, None).unwrap();
    let words = read.spoken();
    let (duration, _) = read.covered();
    let first = 1 + words.iter().position(|word| word.at >= 10.5 && word.at + 3.0 < (duration - TAIL).min(word.segment_end)).unwrap();
    let at = words[first - 1].at;
    let (address, server) = serve_once(|_| mp4(&footage()));
    let stocks: Vec<Box<dyn Stock>> = vec![Box::new(Shelf(vec![found(42, "city street", 5.0, &[(&format!("{address}/42.mp4"), 1080, 1920)])], Default::default()))];
    let (folder, cache, allowed, cancel) = (work(), work(), Allowed::test(&address), Cancel::default());
    let added = |doc: &Value, opening: f64, strict: bool| {
        let model = Model(json!({"moments": [{"from": first, "to": first + 1, "query": "lion walking"}]}));
        add(&Sources { opening, strict, ..sources(&folder, &cache, &stocks, &allowed, &cancel) }, doc, Some("en"), || Ok(Box::new(model))).unwrap()
    };
    // The service's video says nothing of a lion.
    assert_eq!(added(&doc, 0.0, true).patch, json!({}));
    // Not before the asked opening has passed, nor while the opening words are on.
    assert_eq!(added(&doc, at + 0.5, false).patch, json!({}));
    let mut hooked = doc.clone();
    hooked["texts"] = json!({"hook": {"kind": "text", "text": "Hear this", "from": {"t": 0}, "to": {"t": at + 0.5}, "x": 0.5, "y": 0.2}});
    assert_eq!(added(&hooked, 0.0, false).patch, json!({}));
    // Where the person looks at it before it goes in, the service is believed as before.
    assert_eq!(added(&doc, 0.0, false).clips.len(), 1);
    server.join().unwrap();
}

#[test]
fn a_wide_search_takes_no_moment_and_no_footage_when_nobody_looks_first() {
    let doc = talk();
    let read = Doc::read(&doc, None).unwrap();
    let words = read.spoken();
    let (duration, _) = read.covered();
    let first = 1 + words.iter().position(|word| word.at >= 10.5 && word.at + 3.0 < (duration - TAIL).min(word.segment_end)).unwrap();
    let (folder, cache, allowed, cancel) = (work(), work(), Allowed::stock(), Cancel::default());
    let asked = std::sync::Arc::new(Mutex::new(Vec::new()));
    let stocks: Vec<Box<dyn Stock>> = vec![Box::new(Shelf(vec![found(42, "people", 5.0, &[("https://cdn.pixabay.com/video/a.mp4", 1080, 1920)])], asked.clone()))];
    let gallery = [kept(1, "people", 9.0, (1080, 1920))];
    // The wide search comes first, and the better one is at the same words.
    let model = Model(json!({"moments": [{"from": first, "to": first + 1, "query": "people"}]}));
    let added = add(&Sources { gallery: &gallery, strict: true, ..sources(&folder, &cache, &stocks, &allowed, &cancel) }, &doc, Some("en"), || Ok(Box::new(model))).unwrap();
    assert_eq!(added.patch, json!({}));
    assert!(asked.lock().unwrap().is_empty());
    let model = Model(json!({"moments": [{"from": first, "to": first + 1, "query": "people"}, {"from": first, "to": first + 1, "query": "a red car"}]}));
    let cars = [kept(2, "red car, road", 9.0, (1080, 1920))];
    let added = add(&Sources { gallery: &cars, strict: true, ..sources(&folder, &cache, &[], &allowed, &cancel) }, &doc, Some("en"), || Ok(Box::new(model))).unwrap();
    assert_eq!(added.clips[0].footage, Footage::Gallery(format!("{:064x}", 2)));
}

#[test]
fn footage_turned_as_the_frame_is_goes_before_any_that_has_to_be_cropped() {
    let doc = talk();
    let read = Doc::read(&doc, None).unwrap();
    let words = read.spoken();
    let (duration, _) = read.covered();
    let first = 1 + words.iter().position(|word| word.at >= 10.5 && word.at + 3.0 < (duration - TAIL).min(word.segment_end)).unwrap();
    let (width, height) = read.canvas();
    let frame = if width > height * 1.1 { (1920, 1080) } else { (1080, 1920) };
    let (fitting, other) = if frame.0 > frame.1 { ((1920, 1080), (1080, 1920)) } else { ((1080, 1920), (1920, 1080)) };
    let model = || Ok(Box::new(Model(json!({"moments": [{"from": first, "to": first + 1, "query": "lion walking"}]}))) as Box<dyn ModelProvider>);
    let cropped = [kept(1, "lion walking", 9.0, other)];

    // The gallery's has to be cropped: a service's that fits is fetched instead.
    let (address, server) = serve_once(|_| mp4(&footage()));
    let shelf = |files: &[(u32, u32)]| -> Vec<Box<dyn Stock>> {
        let urls: Vec<(String, u32, u32)> = files.iter().map(|(width, height)| (format!("{address}/42.mp4"), *width, *height)).collect();
        let files: Vec<(&str, u32, u32)> = urls.iter().map(|(url, width, height)| (url.as_str(), *width, *height)).collect();
        vec![Box::new(Shelf(vec![found(42, "lion walking", 9.0, &files)], Default::default()))]
    };
    let (cache, allowed, cancel) = (work(), Allowed::test(&address), Cancel::default());
    let (stocks, folder) = (shelf(&[fitting]), work());
    let added = add(&Sources { gallery: &cropped, ..sources(&folder, &cache, &stocks, &allowed, &cancel) }, &doc, Some("en"), model).unwrap();
    server.join().unwrap();
    assert!(matches!(added.clips[0].footage, Footage::Fetched(_)), "{added:?}");

    // No service has one that fits: the gallery's is used, and nothing is downloaded.
    let (stocks, cache, folder) = (shelf(&[other]), work(), work());
    let added = add(&Sources { gallery: &cropped, ..sources(&folder, &cache, &stocks, &allowed, &cancel) }, &doc, Some("en"), model).unwrap();
    assert_eq!(added.clips[0].footage, Footage::Gallery(format!("{:064x}", 1)));
}

#[test]
fn a_gallery_video_turned_as_the_frame_is_goes_first() {
    let one = |id: u64, width: u32, height: u32| Held { source: "pexels".into(), id, hash: format!("{id:064}"), page: String::new(), author: String::new(), words: "a lion".into(), duration: 5.0, width, height, fps: 30.0 };
    let gallery = [one(1, 1080, 1920), one(2, 1920, 1080), one(3, 1080, 1080)];
    for (frame, id) in [((1080, 1920), 1), ((1920, 1080), 2), ((1080, 1080), 3)] {
        assert_eq!(held(&gallery, "lion", 2.0, &BTreeSet::new(), frame).unwrap().id, id, "{frame:?}");
    }
}
