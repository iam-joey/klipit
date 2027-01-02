//! The S3 store against a real S3-compatible server on this machine (MinIO or any like it; started by the person running the tests, see
//! `docs/cloud-foundation.md`, "Storage"). With none reachable, each test says so and passes. Nothing here calls a paid service.
//!
//! Where it looks: `CLIPKIT_TEST_S3_ENDPOINT` (default `http://127.0.0.1:9100`), `CLIPKIT_TEST_S3_KEY` / `CLIPKIT_TEST_S3_SECRET`
//! (defaults `ckminio` / `ckminio-secret-1`). Each run makes its own bucket.

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use clipkit_engine::objects::s3::S3Store;
use clipkit_engine::objects::{ObjectStore, S3Config};

fn endpoint() -> String {
    std::env::var("CLIPKIT_TEST_S3_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:9100".into())
}

fn store(bucket: &str, secret: Option<&str>) -> Option<S3Store> {
    let address = endpoint();
    let host = address.trim_start_matches("http://").trim_start_matches("https://").trim_end_matches('/').to_string();
    let reachable = host.parse().ok().or_else(|| std::net::ToSocketAddrs::to_socket_addrs(&host).ok()?.next()).is_some_and(|socket: std::net::SocketAddr| std::net::TcpStream::connect_timeout(&socket, Duration::from_secs(1)).is_ok());
    if !reachable {
        eprintln!("skipped: no S3-compatible server at {address} (docker run -d --name ck-minio -p 9100:9000 ... see docs/cloud-foundation.md)");
        return None;
    }
    let config = S3Config {
        endpoint: address,
        region: "auto".into(),
        bucket: bucket.into(),
        access_key_id: std::env::var("CLIPKIT_TEST_S3_KEY").unwrap_or_else(|_| "ckminio".into()),
        secret_access_key: secret.map(str::to_string).unwrap_or_else(|| std::env::var("CLIPKIT_TEST_S3_SECRET").unwrap_or_else(|_| "ckminio-secret-1".into())),
        prefix: String::new(),
        path_style: true,
    };
    Some(S3Store::new(&config).unwrap())
}

fn scratch(name: &str) -> PathBuf {
    let dir = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-s3-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn bucket_name(test: &str) -> String {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    format!("ckt-{test}-{stamp}-{}", std::process::id())
}

fn http_get(url: &str, range: Option<&str>) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    let mut request = ureq::get(url);
    if let Some(range) = range {
        request = request.set("Range", range);
    }
    let response = match request.call() {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(other) => return Err(other.to_string()),
    };
    let status = response.status();
    let headers = response.headers_names().into_iter().map(|name| (name.to_ascii_lowercase(), response.header(&name).unwrap_or_default().to_string())).collect();
    let mut body = Vec::new();
    response.into_reader().read_to_end(&mut body).unwrap();
    Ok((status, headers, body))
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(have, _)| have == name).map(|(_, value)| value.as_str())
}

#[test]
fn put_get_list_presign_and_delete_work_against_a_real_bucket() {
    let Some(store) = store(&bucket_name("basic"), None) else { return };
    store.create_bucket().unwrap();
    store.check().unwrap();
    let dir = scratch("basic");
    let file = dir.join("clip.mp4");
    let bytes: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(&file, &bytes).unwrap();

    // A key with spaces and a non-ASCII letter, as a clip's title can make.
    let key = "users/1/exports/Mon talk é/clip 1.mp4";
    store.put(key, &file).unwrap();
    store.put("users/1/videos/a/previews/c1.mp4", &file).unwrap();
    store.put("users/2/videos/a/previews/c1.mp4", &file).unwrap();

    let listed = store.list("users/1/").unwrap();
    assert_eq!(listed.iter().map(|item| item.key.as_str()).collect::<Vec<_>>(), [key, "users/1/videos/a/previews/c1.mp4"]);
    assert!(listed.iter().all(|item| item.size == bytes.len() as u64));

    let back = dir.join("deep/er/back.mp4");
    assert_eq!(store.get(key, &back).unwrap(), bytes.len() as u64);
    assert_eq!(std::fs::read(&back).unwrap(), bytes);
    assert!(!back.with_extension("part").exists());

    // The presigned link: the whole object, a Range of it (straight from the bucket), and a download name.
    let link = store.presigned_get(key, Duration::from_secs(60), None).unwrap();
    let (status, headers, body) = http_get(&link, None).unwrap();
    assert_eq!((status, body.len()), (200, bytes.len()), "{headers:?}");
    assert_eq!(header(&headers, "content-type"), Some("video/mp4"));
    let (status, headers, body) = http_get(&link, Some("bytes=100-199")).unwrap();
    assert_eq!((status, body.as_slice()), (206, &bytes[100..200]));
    assert_eq!(header(&headers, "content-range"), Some(format!("bytes 100-199/{}", bytes.len()).as_str()));
    let saved = store.presigned_get(key, Duration::from_secs(60), Some("My \"clip\" é.mp4")).unwrap();
    let (status, headers, _) = http_get(&saved, Some("bytes=0-9")).unwrap();
    let disposition = header(&headers, "content-disposition").unwrap_or_default().to_string();
    assert!(status == 206 && disposition.starts_with("attachment;") && disposition.contains("filename*=UTF-8''My%20%22clip%22%20%C3%A9.mp4"), "{status} {disposition}");
    // A link cannot be turned into another object's: changing the key breaks the signature.
    let other = link.replace("users/1/videos", "users/2/videos").replace("users%2F1%2Fexports", "users%2F2%2Fexports");
    let other = if other == link { link.replace("clip%201", "clip%202") } else { other };
    assert_ne!(http_get(&other, None).unwrap().0, 200);

    store.delete(key).unwrap();
    store.delete(key).unwrap();
    assert_eq!(http_get(&link, None).unwrap().0, 404);
    assert!(store.get(key, &dir.join("gone.mp4")).is_err() && !dir.join("gone.mp4").exists());
    assert_eq!(store.list("users/1/").unwrap().len(), 1);
    for item in store.list("").unwrap() {
        store.delete(&item.key).unwrap();
    }
    assert!(store.list("").unwrap().is_empty());
}

#[test]
fn a_file_bigger_than_one_request_goes_in_parts_and_comes_back_the_same() {
    let Some(store) = store(&bucket_name("big"), None) else { return };
    store.create_bucket().unwrap();
    let dir = scratch("big");
    let file = dir.join("source.mp4");
    // 70 MB: past the 64 MiB limit of a single request, so three parts of 32 MiB, 32 MiB and the rest.
    let size = 70 * 1_000_000usize;
    let bytes: Vec<u8> = (0..size).map(|n| ((n * 31 + n / 7) % 253) as u8).collect();
    std::fs::write(&file, &bytes).unwrap();
    let began = std::time::Instant::now();
    store.put("uploads/big.mp4", &file).unwrap();
    let up = began.elapsed();
    let listed = store.list("uploads/").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].size, size as u64);
    let back = dir.join("back.mp4");
    let began = std::time::Instant::now();
    store.get("uploads/big.mp4", &back).unwrap();
    eprintln!("70 MB multipart: up {up:?}, down {:?}", began.elapsed());
    assert!(std::fs::read(&back).unwrap() == bytes, "the bytes came back different");
    store.delete("uploads/big.mp4").unwrap();
}

#[test]
fn a_wrong_secret_fails_and_the_error_shows_neither_key_nor_address_signature() {
    let Some(good) = store(&bucket_name("auth"), None) else { return };
    good.create_bucket().unwrap();
    let bad = store(&bucket_name("auth"), Some("not-the-secret")).unwrap();
    let dir = scratch("auth");
    std::fs::write(dir.join("a.mp4"), b"x").unwrap();
    let errors = [format!("{:#}", bad.put("k.mp4", &dir.join("a.mp4")).unwrap_err()), format!("{:#}", bad.list("").unwrap_err()), format!("{:#}", bad.get("k.mp4", &dir.join("b.mp4")).unwrap_err())];
    for text in &errors {
        assert!(text.contains("403") || text.contains("401"), "{text}");
        for secret in ["ckminio", "not-the-secret", "X-Amz", "127.0.0.1", "http"] {
            assert!(!text.contains(secret), "{secret} leaked in: {text}");
        }
    }
    // A bucket that is not there is named for what it is.
    let missing = store("ckt-no-such-bucket", None).unwrap();
    let text = format!("{:#}", missing.list("").unwrap_err());
    assert!(text.contains("NoSuchBucket"), "{text}");
}
