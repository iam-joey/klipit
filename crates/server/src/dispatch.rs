//! `POST /api/cmd/{name}`: from a name and a JSON object to a call of the app core, and back to JSON.
//!
//! The list of commands is the core's (`clipkit_app::command_table!`); this file only turns the arguments into the types each
//! command takes and the answer into JSON. Nothing in it is written per command.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use clipkit_app::{Core, Reply};
use clipkit_engine::problem::{Code, Problem};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// The arguments of a command: the JSON object the screen passes to `invoke(name, args)`. A key may be `camelCase` (as Tauri takes
/// it) or `snake_case` (as the command's parameter is written).
pub struct Args(pub Map<String, Value>);

impl Args {
    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Reply<T> {
        let camel = camel_case(name);
        let value = self.0.get(name).or_else(|| self.0.get(&camel)).cloned().unwrap_or(Value::Null);
        serde_json::from_value(value).map_err(|error| Problem::new(Code::BadInput, format!("The argument \"{camel}\" is missing or not the right kind.")).detail(error.to_string()))
    }
}

pub fn camel_case(snake: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in snake.chars() {
        if c == '_' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// A call, running. `None` when there is no command of that name.
pub type Call<'a> = Pin<Box<dyn Future<Output = Option<Reply<Value>>> + Send + 'a>>;

/// What runs the commands: the app core, or a stand-in in tests.
pub trait Backend: Send + Sync {
    fn call<'a>(&'a self, name: &'a str, args: Args) -> Call<'a>;

    /// Whether any job is running or queued (reported on `/api/health`, so that a gateway keeps a busy worker up).
    fn busy(&self) -> bool {
        false
    }

    /// How the request being answered reached the server (`https://host`), before an Instagram command runs.
    fn note_origin(&self, _url: &str, _trusted: bool) {}

    /// Facebook's answer to the login (`/instagram/callback`), handled in-process. Blocks until the login ends. None: no login can be
    /// answered here.
    fn login_callback(&self, _query: &std::collections::HashMap<String, String>) -> Option<clipkit_instagram::service::LoginPage> {
        None
    }
}

/// The app core as a backend.
pub struct CoreBackend(pub Arc<Core>);

impl Backend for CoreBackend {
    fn call<'a>(&'a self, name: &'a str, args: Args) -> Call<'a> {
        Box::pin(call_core(&self.0, name, args))
    }

    fn busy(&self) -> bool {
        self.0.busy()
    }

    fn note_origin(&self, url: &str, trusted: bool) {
        self.0.instagram_note_origin(url, trusted);
    }

    fn login_callback(&self, query: &std::collections::HashMap<String, String>) -> Option<clipkit_instagram::service::LoginPage> {
        Some(self.0.instagram_login_callback(query))
    }
}

fn json_of<T: serde::Serialize>(value: &T) -> Reply<Value> {
    serde_json::to_value(value).map_err(|error| Problem::new(Code::Unexpected, "The answer could not be written.").detail(error.to_string()))
}

macro_rules! dispatch_table {
    ($($name:ident($($arg:ident : $ty:ty),*) -> $ret:ty;)*) => {
        async fn call_core(core: &Core, name: &str, args: Args) -> Option<Reply<Value>> {
            let _ = &args;
            $(
                if name == stringify!($name) {
                    return Some(
                        async {
                            $( let $arg: $ty = args.get(stringify!($arg))?; )*
                            let answer: $ret = core.$name($($arg),*).await?;
                            json_of(&answer)
                        }
                        .await,
                    );
                }
            )*
            None
        }

        /// Every shared command: name, arguments (name and type) and the type of the answer. For the docs.
        pub const SHARED: &[(&str, &[(&str, &str)], &str)] = &[
            $( (stringify!($name), &[$((stringify!($arg), stringify!($ty))),*], stringify!($ret)) ),*
        ];
    };
}

clipkit_app::command_table!(dispatch_table);

/// The answer for a command that only means something in the desktop window.
pub fn unavailable(name: &str) -> Problem {
    Problem::new(Code::BadInput, "This is not available in the web app.").detail(name.to_string())
}

/// The HTTP status of a failed command: the reason, as far as a status says it. The body is always the `Problem`.
pub fn status_of(problem: &Problem) -> u16 {
    match problem.code {
        Code::BadInput | Code::BadFile | Code::NotAVideo => 400,
        Code::NotFound => 404,
        Code::Busy | Code::Cancelled => 409,
        Code::NoInternet | Code::ServiceDown | Code::BadReply => 502,
        Code::TookTooLong => 504,
        _ => 500,
    }
}
