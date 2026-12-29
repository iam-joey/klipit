//! Object storage through the whole of Clipkit Cloud: the real gateway, real `clipkit-server` workers, and a real S3-compatible server
//! on this machine (MinIO or like; see `docs/cloud-foundation.md`, "Storage"). Skipped, with a message, when any of them is missing:
//! no S3 server at `CLIPKIT_TEST_S3_ENDPOINT` (default `http://127.0.0.1:9100`), `clipkit-server` not built, no `ffmpeg`.
//! The test pickers and speech are fakes; nothing leaves this machine.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{HeaderMap, Method, StatusCode};
use clipkit_cloud::auth::Signups;
use clipkit_cloud::{proxy, routes, Config, Gateway};
use clipkit_engine::objects::s3::S3Store;
use clipkit_engine::objects::{ObjectStore, S3Config};
use http_body_util::BodyExt;
use serde_json::{json, Value};

struct Harness {
    base: String,
    data: PathBuf,
    client: proxy::Client,
    _dir: tempfile::TempDir,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: hyper::body::Incoming,
}

impl Reply {
    async fn json(self) -> (StatusCode, Value) {
        let bytes = self.body.collect().await.unwrap().to_bytes();
        (self.status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }
}

impl Harness {
    async fn call(&self, method: Method, path: &str, cookie: &str, extra: &[(&str, &str)], body: Body) -> Reply {
        let mut request = axum::http::Request::builder().method(method).uri(format!("{}{path}", self.base)).header("cookie", cookie);
        for (name, value) in extra {
            request = request.header(*name, *value);
        }
        let answer = self.client.request(request.body(body).unwrap()).await.unwrap();
        let (head, body) = answer.into_parts();
        Reply { status: head.status, headers: head.headers, body }
    }

    async fn cmd(&self, cookie: &str, name: &str, args: Value) -> (StatusCode, Value) {
        self.call(Method::POST, &format!("/api/cmd/{name}"), cookie, &[("content-type", "application/json")], Body::from(args.to_string())).await.json().await
    }

    async fn signup(&self, email: &str) -> String {
        let request = axum::http::Request::post(format!("{}/auth/signup", self.base))
            .header("content-type", "application/json")
            .body(Body::from(json!({ "email": email, "password": "a long enough password" }).to_string()))
            .unwrap();
        let answer = self.client.request(request).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        answer.headers().get("set-cookie").unwrap().to_str().unwrap().split(';').next().unwrap().to_string()
    }

    async fn file(&self, cookie: &str, path: &Path, download: bool) -> Reply {
        let query = format!("/api/file?path={}{}", path.to_string_lossy().replace('/', "%2F").replace(' ', "%20"), if download { "&download=1" } else { "" });
        self.call(Method::GET, &query, cookie, &[], Body::empty()).await
    }

    /// Runs a job command and waits until it is done.
    async fn job(&self, cookie: &str, name: &str, args: Value) -> Value {
        let (status, view) = self.cmd(cookie, name, args).await;
        assert_eq!(status, StatusCode::OK, "{name}: {view}");
        let id = view["id"].clone();
        let deadline = Instant::now() + Duration::from_secs(240);
        loop {
            let (_, job) = self.cmd(cookie, "get_job", json!({ "id": id })).await;
            match job["state"].as_str() {
                Some("done") => return job,
                Some("failed") | Some("cancelled") => panic!("{name} ended badly: {job}"),
                _ => {}
            }
            assert!(Instant::now() < deadline, "{name} did not finish: {job}");
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
}

fn real_server() -> Option<PathBuf> {
    let near = std::env::current_exe().ok().into_iter().flat_map(|exe| exe.ancestors().skip(1).take(6).map(|dir| dir.join("clipkit-server")).collect::<Vec<_>>());
    std::env::var_os("CLIPKIT_SERVER_BIN").map(PathBuf::from).into_iter().chain(near).find(|path| path.is_file())
}

fn s3_config(bucket: &str) -> Option<S3Config> {
    let endpoint = std::env::var("CLIPKIT_TEST_S3_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:9100".into());
    let host = endpoint.trim_start_matches("http://").trim_end_matches('/');
    let socket: SocketAddr = std::net::ToSocketAddrs::to_socket_addrs(host).ok()?.next()?;
    std::net::TcpStream::connect_timeout(&socket, Duration::from_secs(1)).ok()?;
    Some(S3Config {
        endpoint,
        region: "auto".into(),
        bucket: bucket.into(),
        access_key_id: std::env::var("CLIPKIT_TEST_S3_KEY").unwrap_or_else(|_| "ckminio".into()),
        secret_access_key: std::env::var("CLIPKIT_TEST_S3_SECRET").unwrap_or_else(|_| "ckminio-secret-1".into()),
        prefix: "test".into(),
        path_style: true,
    })
}

fn find_files(folder: &Path, extension: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(find_files(&path, extension));
        } else if path.extension().is_some_and(|have| have == extension) {
            found.push(path);
        }
    }
    found
}

fn walk_all(folder: &Path) -> Vec<String> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            all.extend(walk_all(&path));
        } else {
            all.push(path.display().to_string());
        }
    }
    all
}

fn multipart(name: &str, bytes: &[u8]) -> (Vec<u8>, String) {
    let boundary = "XCLIPKITBOUNDARY";
    let mut body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: video/mp4\r\n\r\n").into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (body, format!("multipart/form-data; boundary={boundary}"))
}

/// A request to the bucket from outside the app (what a browser does after the redirect).
async fn from_bucket(url: String, range: Option<&'static str>) -> (u16, Vec<(String, String)>, Vec<u8>) {
    tokio::task::spawn_blocking(move || {
        let mut request = ureq::get(&url);
        if let Some(range) = range {
            request = request.set("Range", range);
        }
        let response = match request.call() {
            Ok(response) => response,
            Err(ureq::Error::Status(_, response)) => response,
            Err(other) => panic!("{other}"),
        };
        let status = response.status();
        let headers = response.headers_names().into_iter().map(|name| (name.to_ascii_lowercase(), response.header(&name).unwrap_or_default().to_string())).collect();
        let mut body = Vec::new();
        std::io::Read::read_to_end(&mut response.into_reader(), &mut body).unwrap();
        (status, headers, body)
    })
    .await
    .unwrap()
}

fn location(reply: &Reply) -> String {
    reply.headers.get("location").unwrap_or_else(|| panic!("no redirect: {}", reply.status)).to_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn videos_live_in_the_bucket_come_back_for_the_next_job_are_served_by_redirect_and_stay_apart_per_user() {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let bucket = format!("ckt-cloud-{stamp}-{}", std::process::id());
    let Some(config) = s3_config(&bucket) else { return eprintln!("skipped: no S3-compatible server reachable (see docs/cloud-foundation.md, Storage)") };
    let Some(bin) = real_server() else { return eprintln!("skipped: clipkit-server is not built (cargo build -p clipkit-server)") };
    if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
        return eprintln!("skipped: ffmpeg is not installed");
    }
    let admin = S3Store::new(&config).unwrap();
    admin.create_bucket().unwrap();

    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("source.mp4");
    let made = std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=30:duration=90", "-f", "lavfi", "-i", "sine=frequency=330:duration=90", "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(&video)
        .status()
        .unwrap();
    assert!(made.success());
    let video_bytes = std::fs::read(&video).unwrap();

    let gateway_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(gateway_dir.path().join("ui")).unwrap();
    std::fs::write(gateway_dir.path().join("ui/index.html"), "<html></html>").unwrap();
    let cfg = Config {
        data: gateway_dir.path().join("data"),
        ui: gateway_dir.path().join("ui"),
        public_url: None,
        trust_proxy: false,
        server_bin: bin,
        signups: Signups::Open,
        invite_codes: vec![],
        worker_idle: Duration::from_secs(600),
        max_heavy_jobs: 2,
        slot_poll: Duration::from_secs(1),
        worker_env: [
            ("PATH", std::env::var("PATH").unwrap_or_default()),
            ("CLIPKIT_FAKE_PICKER", "1".into()),
            ("CLIPKIT_FAKE_SPEECH", "1".into()),
            ("CLIPKIT_SECRET_STORE", "env".into()),
            ("CLIPKIT_STORAGE", "s3".into()),
            ("CLIPKIT_S3_ENDPOINT", config.endpoint.clone()),
            ("CLIPKIT_S3_BUCKET", bucket.clone()),
            ("CLIPKIT_S3_ACCESS_KEY_ID", config.access_key_id.clone()),
            ("CLIPKIT_S3_SECRET_ACCESS_KEY", config.secret_access_key.clone()),
            ("CLIPKIT_S3_PREFIX", "test".into()),
            ("CLIPKIT_S3_PATH_STYLE", "true".into()),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect(),
        worker_start_timeout: Duration::from_secs(60),
        credits: Default::default(),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let data = cfg.data.clone();
    let gateway = Gateway::new(cfg, port).unwrap();
    gateway.spawn_keeper();
    let app = routes::router(gateway.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let h = Harness { base: format!("http://127.0.0.1:{port}"), data, client: proxy::new_client(), _dir: gateway_dir };

    let (a, b) = (h.signup("a@example.com").await, h.signup("b@example.com").await);
    // Wake both workers so each has a home.
    assert_eq!(h.cmd(&a, "get_settings", json!({})).await.0, StatusCode::OK);
    assert_eq!(h.cmd(&b, "get_settings", json!({})).await.0, StatusCode::OK);
    let (home_a, home_b) = (h.data.join("users/1"), h.data.join("users/2"));

    // ---- upload: on the disk and, a moment later, in the bucket under this user's prefix
    let (body, kind) = multipart("My Talk.mp4", &video_bytes);
    let (status, uploaded) = h.call(Method::POST, "/api/upload", &a, &[("content-type", &kind)], Body::from(body)).await.json().await;
    assert_eq!(status, StatusCode::OK, "{uploaded}");
    let upload = PathBuf::from(uploaded["path"].as_str().unwrap());
    assert!(upload.starts_with(&home_a) && upload.is_file());
    let upload_key = format!("test/users/1/uploads/{}", upload.file_name().unwrap().to_string_lossy());
    for _ in 0..100 {
        if admin.list(&upload_key).unwrap().len() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let log = walk_all(&h.data.join("users/1/logs")).iter().chain(walk_all(&h.data.join("logs")).iter()).map(|file| std::fs::read_to_string(file).unwrap_or_default()).collect::<Vec<_>>().join("\n");
    assert!(!admin.list(&upload_key).unwrap().is_empty(), "the upload was stored in the bucket; worker log: {}", log.lines().filter(|line| line.contains("WARN") || line.contains("ERROR") || line.contains("storage")).collect::<Vec<_>>().join("\n"));
    assert_eq!(admin.list(&upload_key).unwrap()[0].size, video_bytes.len() as u64, "the upload was stored in the bucket");

    // ---- find clips: the job runs on the disk, then its files go to the bucket and the sources leave the disk
    let job = h.job(&a, "find_clips", json!({ "options": { "input": upload, "content_type": "podcast", "count": "3" } })).await;
    let key = job["video_key"].as_str().expect("the job knows its video").to_string();
    let prefix = format!("test/users/1/videos/{key}/");
    for _ in 0..200 {
        if !upload.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!upload.exists(), "the local upload is removed once processing is finished");
    let in_bucket: Vec<String> = admin.list("test/").unwrap().into_iter().map(|item| item.key).collect();
    assert!(in_bucket.iter().all(|name| name.starts_with("test/users/1/")), "{in_bucket:?}");
    assert!(in_bucket.iter().any(|name| name.starts_with(&format!("{prefix}previews/")) && name.ends_with(".mp4")), "clips are stored: {in_bucket:?}");
    assert!(in_bucket.contains(&upload_key));
    let video_dir = home_a.join("videos").join(&key);
    assert!(!video_dir.join("speech.wav").exists(), "the sound is not kept on the disk");
    assert!(find_files(&video_dir.join("sections"), "mp4").is_empty(), "no downloaded picture is kept on the disk");
    assert!(video_dir.join("transcript.json").exists(), "the small records stay");

    // ---- serving: /api/file answers a redirect, Range goes to the bucket, a download carries its name
    let (_, results) = h.cmd(&a, "open_video", json!({ "key": key })).await;
    let preview = PathBuf::from(results["clips"][0]["preview"].as_str().unwrap_or_else(|| panic!("a preview: {results} job {job}")));
    let served = h.file(&a, &preview, false).await;
    assert_eq!(served.status, StatusCode::FOUND);
    assert_eq!(served.headers.get("cache-control").unwrap(), "no-store");
    let link = location(&served);
    assert!(link.starts_with(&config.endpoint) && link.contains("X-Amz-Expires") && !link.contains("a%40example"), "{link}");
    let (status, headers, bytes) = from_bucket(link.clone(), Some("bytes=0-99")).await;
    assert_eq!((status, bytes.len()), (206, 100), "{headers:?}");
    assert!(headers.iter().any(|(name, value)| name == "content-type" && value == "video/mp4"));
    let whole = from_bucket(link, None).await;
    assert_eq!(whole.2, std::fs::read(&preview).unwrap(), "the bucket has the very bytes of the clip");
    let saved = h.file(&a, &preview, true).await;
    let (_, headers, _) = from_bucket(location(&saved), Some("bytes=0-9")).await;
    assert!(headers.iter().any(|(name, value)| name == "content-disposition" && value.starts_with("attachment;") && value.contains(preview.file_name().unwrap().to_str().unwrap())), "{headers:?}");

    // ---- the second user cannot reach the first's files, by path or by guessing the same place in their own home
    assert_eq!(h.file(&b, &preview, false).await.status, StatusCode::NOT_FOUND, "B asks for A's path");
    let guess = home_b.join(preview.strip_prefix(&home_a).unwrap());
    assert_eq!(h.file(&b, &guess, false).await.status, StatusCode::NOT_FOUND, "the same place in B's own home is B's, and empty");
    let escape = format!("{}/../1/{}", home_b.display(), preview.strip_prefix(&home_a).unwrap().display());
    let refused = h.file(&b, Path::new(&escape), false).await.status;
    assert!(refused == StatusCode::NOT_FOUND || refused == StatusCode::BAD_REQUEST, "a path with .. is refused: {refused}");
    assert_ne!(h.cmd(&b, "open_video", json!({ "key": key })).await.0, StatusCode::OK, "B has no such video");
    assert!(admin.list("test/users/2/").unwrap().is_empty(), "B stored nothing, and A's keys are all under users/1");

    // ---- the next job needs the sources: they come back from the bucket, are used, and leave the disk again
    let size = results["sizes"][0]["id"].as_str().unwrap_or("1080").to_string();
    let clip_id = results["clips"][0]["id"].as_str().unwrap().to_string();
    h.job(&a, "export_clips", json!({ "key": key, "ids": [clip_id], "size": size })).await;
    let exports = find_files(&home_a.join("exports"), "mp4");
    assert!(!exports.is_empty(), "the export was made");
    let stored_exports = || admin.list("test/users/1/exports/").unwrap().into_iter().map(|item| item.key).collect::<Vec<_>>();
    for _ in 0..100 {
        if exports.iter().all(|file| stored_exports().iter().any(|key| key.ends_with(&*file.file_name().unwrap().to_string_lossy()))) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(exports.iter().all(|file| stored_exports().iter().any(|key| key.ends_with(&*file.file_name().unwrap().to_string_lossy()))), "finished clips are stored: {:?}", stored_exports());
    assert!(find_files(&video_dir.join("sections"), "mp4").is_empty() && !video_dir.join("speech.wav").exists() && !upload.exists(), "the sources left the disk again");
    let download = h.file(&a, &exports[0], true).await;
    assert_eq!(download.status, StatusCode::FOUND);
    assert!(location(&download).contains("response-content-disposition"), "the saved name is part of the link");

    // A screen that reads the picture (a cover) brings the sources back first.
    let (status, cover) = h.cmd(&a, "make_cover", json!({ "key": key, "clip": clip_id })).await;
    assert_eq!(status, StatusCode::OK, "{cover}");
    assert!(video_dir.join("speech.wav").exists() && upload.exists(), "restored for the screen: {:?} / bucket {:?}", walk_all(&video_dir).into_iter().filter(|name| !name.ends_with(".png")).collect::<Vec<_>>(), admin.list("test/users/1/videos/").unwrap().iter().map(|item| item.key.clone()).collect::<Vec<_>>());

    // ---- deleting the video deletes its objects and the upload
    let (status, freed) = h.cmd(&a, "delete_video", json!({ "key": key })).await;
    assert_eq!(status, StatusCode::OK, "{freed}");
    assert!(admin.list(&prefix).unwrap().is_empty(), "{:?}", admin.list(&prefix).unwrap());
    assert!(admin.list(&upload_key).unwrap().is_empty(), "the upload is deleted with the video");
    assert!(!video_dir.exists());

    for item in admin.list("").unwrap() {
        admin.delete(&item.key).unwrap();
    }
}
