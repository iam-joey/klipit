//! The tool server: the Model Context Protocol, spoken by hand.
//!
//! MCP is JSON-RPC 2.0 with five methods that matter to us (`initialize`, `notifications/initialized`, `ping`,
//! `tools/list` and `tools/call`). That is about 100 lines, so it is written here instead of pulling in an MCP crate with an
//! async runtime (`rmcp` brings tokio, and the engine is synchronous). The protocol sits on two carriers: standard input and
//! output (`clipkit mcp`, which the model's program starts itself) and HTTP on this computer (`serve`, which the app runs in
//! its own process, so that the app and the model's tools share one open clip).
//!
//! The HTTP carrier is the one that is guarded: every request must carry the chat's secret as a bearer token, the `Host`
//! must be this computer's address (a web page cannot reach it by rebinding a name), and a request from a web page (it has
//! an `Origin`) is refused. The carrier on standard input has no secret: the pipe is only between the two programs.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

use super::session::ClipChat;
use super::tools;

/// The versions of the protocol this server speaks, newest first.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// The name the tools are given in the model's program: `mcp__clipkit__trim`.
pub const SERVER_NAME: &str = "clipkit";
/// The biggest request body taken, in bytes.
const MOST_BODY: usize = 1 << 20;

/// What a call to `handle` can refuse.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The chat's secret was not given, or is not the right one.
    Unauthorized,
}

pub struct McpServer {
    chat: Arc<Mutex<ClipChat>>,
    secret: Option<String>,
    refused: AtomicUsize,
}

impl McpServer {
    /// A server for `chat`. With a `secret`, every request must present it.
    pub fn new(chat: Arc<Mutex<ClipChat>>, secret: Option<String>) -> Self {
        Self {
            chat,
            secret,
            refused: AtomicUsize::new(0),
        }
    }

    /// How many requests were turned away for want of the secret.
    pub fn refused(&self) -> usize {
        self.refused.load(Ordering::Relaxed)
    }

    pub fn chat(&self) -> &Arc<Mutex<ClipChat>> {
        &self.chat
    }

    /// Answers one request (or a batch of them). `None` when it was a notification, which has no answer.
    pub fn handle(&self, presented: Option<&str>, body: &str) -> Result<Option<String>, Refused> {
        if let Some(secret) = &self.secret {
            if !presented.is_some_and(|presented| same(presented, secret)) {
                self.refused.fetch_add(1, Ordering::Relaxed);
                return Err(Refused::Unauthorized);
            }
        }
        let message: Value = match serde_json::from_str(body) {
            Ok(message) => message,
            Err(_) => {
                return Ok(Some(
                    failure(Value::Null, -32700, "That is not JSON.").to_string(),
                ))
            }
        };
        let answer = match message {
            Value::Array(batch) => {
                let answers: Vec<Value> = batch.iter().filter_map(|one| self.one(one)).collect();
                (!answers.is_empty()).then_some(Value::Array(answers))
            }
            one => self.one(&one),
        };
        Ok(answer.map(|answer| answer.to_string()))
    }

    fn one(&self, message: &Value) -> Option<Value> {
        let id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str);
        let (Some(method), Some(id)) = (method, id) else {
            // A notification (no id), or an answer to us: nothing to say back.
            return match method {
                Some(_) => None,
                None => Some(failure(Value::Null, -32600, "That is not a request.")),
            };
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        Some(match method {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(Value::as_str);
                let version = VERSIONS
                    .iter()
                    .find(|known| Some(**known) == asked)
                    .unwrap_or(&VERSIONS[0]);
                success(
                    id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": {"tools": {"listChanged": false}},
                        "serverInfo": {"name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION")}
                    }),
                )
            }
            "ping" => success(id, json!({})),
            "tools/list" => success(
                id,
                json!({"tools": tools::all().iter().map(|tool| json!({
                    "name": tool.name,
                    "description": tool.description,
                    "inputSchema": tool.schema,
                    "annotations": {"readOnlyHint": tool.read_only},
                })).collect::<Vec<_>>()}),
            ),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Some(failure(id, -32602, "A tool call needs a name."));
                };
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                let answer = {
                    let mut chat = self
                        .chat
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    tools::call(&mut chat, name, &args)
                };
                success(
                    id,
                    json!({"content": [{"type": "text", "text": answer.text}], "isError": answer.is_error}),
                )
            }
            other => failure(id, -32601, &format!("There is no method {other}.")),
        })
    }
}

fn success(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn failure(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// Whether two secrets are the same, taking as long whichever place they differ.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut difference = a.len() ^ b.len();
    for index in 0..a.len().max(b.len()) {
        difference |=
            usize::from(a.get(index).copied().unwrap_or(0) ^ b.get(index).copied().unwrap_or(0));
    }
    difference == 0
}

/// A secret nobody can guess: 32 random bytes of the system's source, in hexadecimal.
pub fn new_secret() -> Result<String> {
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// A random version 4 UUID, for a session of the model's program.
pub fn new_uuid() -> Result<String> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

// ---------------------------------------------------------------------- standard input and output

/// Serves the protocol on standard input and output until the other end closes it: one JSON message a line.
pub fn serve_stdio(server: &McpServer) -> Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(Some(answer)) = server.handle(None, &line) {
            writeln!(stdout, "{answer}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------- HTTP on this computer

/// The tool server on an address of this computer, which the model's program is told to connect to.
pub struct HttpServer {
    pub port: u16,
    pub secret: String,
    stop: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
}

/// Starts serving `server` on a free port of 127.0.0.1. Every request must present `server`'s secret.
pub fn serve(server: Arc<McpServer>, secret: String) -> Result<HttpServer> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let accepting = std::thread::spawn(move || {
        for stream in listener.incoming() {
            if flag.load(Ordering::Relaxed) {
                break;
            }
            let Ok(stream) = stream else { continue };
            let server = server.clone();
            std::thread::spawn(move || {
                let _ = answer(&server, stream, port);
            });
        }
    });
    Ok(HttpServer {
        port,
        secret,
        stop,
        accepting: Some(accepting),
    })
}

impl HttpServer {
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    /// What `claude --mcp-config` is given: this server, with the secret in a header.
    pub fn config(&self) -> Value {
        json!({"mcpServers": {SERVER_NAME: {
            "type": "http",
            "url": self.url(),
            "headers": {"Authorization": format!("Bearer {}", self.secret)}
        }}})
    }

    pub fn stop(mut self) {
        self.shut();
    }

    fn shut(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wakes the thread that waits for a connection.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.accepting.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.shut();
    }
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

fn read_request(stream: &TcpStream) -> Result<Request> {
    let mut reader = BufReader::new(stream.take(MOST_BODY as u64 + 16 * 1024));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, path) = (
        parts.next().unwrap_or_default().to_string(),
        parts.next().unwrap_or_default().to_string(),
    );
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim_end().is_empty() {
            break;
        }
        if headers.len() > 64 {
            anyhow::bail!("too many headers");
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    let length = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MOST_BODY {
        anyhow::bail!("body too big");
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    Ok(Request {
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

fn reply(mut stream: &TcpStream, status: &str, body: &str) -> Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()?;
    Ok(())
}

/// What the HTTP carrier answers to one request: the status line and the body.
pub fn respond(
    server: &McpServer,
    port: u16,
    request_head: (&str, &str),
    headers: &[(String, String)],
    body: &str,
) -> (&'static str, String) {
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };
    let (method, path) = request_head;
    // A web page cannot be the caller: it would send an Origin. A rebinding name would send a Host that is not ours.
    let host_ok = header("host").is_some_and(|host| {
        host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
    });
    if header("origin").is_some() || !host_ok {
        return ("403 Forbidden", String::new());
    }
    if path.split('?').next() != Some("/mcp") {
        return ("404 Not Found", String::new());
    }
    if method != "POST" {
        return ("405 Method Not Allowed", String::new());
    }
    let bearer = header("authorization").and_then(|value| value.strip_prefix("Bearer "));
    match server.handle(bearer, body) {
        Err(Refused::Unauthorized) => ("401 Unauthorized", String::new()),
        Ok(None) => ("202 Accepted", String::new()),
        Ok(Some(answer)) => ("200 OK", answer),
    }
}

fn answer(server: &McpServer, stream: TcpStream, port: u16) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    let request = read_request(&stream)?;
    let (status, body) = respond(
        server,
        port,
        (&request.method, &request.path),
        &request.headers,
        &request.body,
    );
    let _ = request.header("content-type");
    reply(&stream, status, &body)
}

#[cfg(test)]
mod tests {
    use super::super::session::tests::chat;
    use super::*;

    fn server(secret: Option<&str>) -> McpServer {
        McpServer::new(
            Arc::new(Mutex::new(chat("chat-mcp"))),
            secret.map(str::to_string),
        )
    }

    fn ask(server: &McpServer, secret: Option<&str>, message: Value) -> Value {
        serde_json::from_str(
            &server
                .handle(secret, &message.to_string())
                .unwrap()
                .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn the_handshake_lists_the_tools_with_their_schemas() {
        let server = server(None);
        let init = ask(
            &server,
            None,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init["result"]["serverInfo"]["name"], "clipkit");
        // A version it does not know is answered with its newest.
        let other = ask(
            &server,
            None,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}}),
        );
        assert_eq!(other["result"]["protocolVersion"], "2025-06-18");
        // A notification has no answer.
        assert_eq!(
            server.handle(
                None,
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string()
            ),
            Ok(None)
        );
        let list = ask(
            &server,
            None,
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), tools::all().len());
        let trim = tools.iter().find(|tool| tool["name"] == "trim").unwrap();
        assert_eq!(trim["inputSchema"]["required"], json!(["start", "end"]));
        assert_eq!(trim["annotations"]["readOnlyHint"], false);
        assert_eq!(
            ask(
                &server,
                None,
                json!({"jsonrpc": "2.0", "id": 3, "method": "ping"})
            )["result"],
            json!({})
        );
        let unknown = ask(
            &server,
            None,
            json!({"jsonrpc": "2.0", "id": 4, "method": "resources/list"}),
        );
        assert_eq!(unknown["error"]["code"], -32601);
        let broken = server.handle(None, "{not json").unwrap().unwrap();
        assert!(broken.contains("-32700"));
    }

    #[test]
    fn a_call_runs_the_tool_and_a_mistake_is_a_result_the_model_can_read() {
        let server = server(None);
        server.chat().lock().unwrap().begin_turn(1);
        let call = |name: &str, args: Value| {
            ask(
                &server,
                None,
                json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": name, "arguments": args}}),
            )
        };
        let done = call("set_look", json!({"name": "warm"}));
        assert_eq!(done["result"]["isError"], false);
        assert!(done["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("The look is now warm"));
        let wrong = call("set_look", json!({"name": "sepia"}));
        assert_eq!(wrong["result"]["isError"], true);
        assert!(wrong["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("not a look"));
        assert_eq!(server.chat().lock().unwrap().clip().effects.len(), 1);
    }

    #[test]
    fn a_call_without_the_chats_secret_is_refused_and_changes_nothing() {
        let server = server(Some("s3cret"));
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "set_look", "arguments": {"name": "warm"}}}).to_string();
        for presented in [
            None,
            Some(""),
            Some("s3cre"),
            Some("s3cret!"),
            Some("S3CRET"),
        ] {
            assert_eq!(
                server.handle(presented, &body),
                Err(Refused::Unauthorized),
                "{presented:?}"
            );
        }
        assert_eq!(
            server.handle(
                None,
                &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}).to_string()
            ),
            Err(Refused::Unauthorized)
        );
        assert!(server.chat().lock().unwrap().clip().effects.is_empty());
        assert_eq!(server.refused(), 6);
        assert!(server
            .handle(Some("s3cret"), &body)
            .unwrap()
            .unwrap()
            .contains("The look is now warm"));
    }

    #[test]
    fn the_http_carrier_wants_the_secret_a_local_host_and_no_origin() {
        let server = server(Some("s3cret"));
        let port = 4711;
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}).to_string();
        let headers = |extra: &[(&str, &str)]| -> Vec<(String, String)> {
            let mut all = vec![("Host".to_string(), format!("127.0.0.1:{port}"))];
            all.extend(
                extra
                    .iter()
                    .map(|(name, value)| (name.to_string(), value.to_string())),
            );
            all
        };
        let status = |method: &str, path: &str, headers: &[(String, String)]| {
            respond(&server, port, (method, path), headers, &body).0
        };
        assert_eq!(
            status(
                "POST",
                "/mcp",
                &headers(&[("Authorization", "Bearer s3cret")])
            ),
            "200 OK"
        );
        assert_eq!(status("POST", "/mcp", &headers(&[])), "401 Unauthorized");
        assert_eq!(
            status(
                "POST",
                "/mcp",
                &headers(&[("Authorization", "Bearer wrong")])
            ),
            "401 Unauthorized"
        );
        assert_eq!(
            status("POST", "/mcp", &headers(&[("Authorization", "s3cret")])),
            "401 Unauthorized"
        );
        // A web page's request carries an Origin; a rebound name carries its own Host.
        assert_eq!(
            status(
                "POST",
                "/mcp",
                &headers(&[
                    ("Authorization", "Bearer s3cret"),
                    ("Origin", "https://evil.example")
                ])
            ),
            "403 Forbidden"
        );
        let rebound = vec![
            ("Host".to_string(), format!("evil.example:{port}")),
            ("Authorization".to_string(), "Bearer s3cret".to_string()),
        ];
        assert_eq!(status("POST", "/mcp", &rebound), "403 Forbidden");
        assert_eq!(
            status(
                "GET",
                "/mcp",
                &headers(&[("Authorization", "Bearer s3cret")])
            ),
            "405 Method Not Allowed"
        );
        assert_eq!(
            status(
                "POST",
                "/other",
                &headers(&[("Authorization", "Bearer s3cret")])
            ),
            "404 Not Found"
        );
    }

    #[test]
    fn over_a_real_socket_a_request_without_the_secret_gets_401_and_with_it_the_tools() {
        let secret = new_secret().unwrap();
        assert_eq!(secret.len(), 64);
        assert_ne!(secret, new_secret().unwrap());
        let server = Arc::new(server(Some(&secret)));
        let http = serve(server, secret.clone()).unwrap();
        let post = |authorization: Option<&str>| -> String {
            let mut stream = TcpStream::connect(("127.0.0.1", http.port)).unwrap();
            let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}).to_string();
            let auth = authorization
                .map(|value| format!("Authorization: {value}\r\n"))
                .unwrap_or_default();
            write!(
                stream,
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                http.port,
                body.len()
            )
            .unwrap();
            let mut text = String::new();
            stream.read_to_string(&mut text).unwrap();
            text
        };
        assert!(post(None).starts_with("HTTP/1.1 401"));
        assert!(post(Some("Bearer nope")).starts_with("HTTP/1.1 401"));
        let ok = post(Some(&format!("Bearer {secret}")));
        assert!(
            ok.starts_with("HTTP/1.1 200") && ok.contains("get_clip_state"),
            "{ok}"
        );
        assert_eq!(http.config()["mcpServers"]["clipkit"]["type"], "http");
        http.stop();
    }

    #[test]
    fn uuids_are_version_4() {
        let id = new_uuid().unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
    }
}
