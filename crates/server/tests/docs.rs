//! `docs/web-api.md` lists every command. The list is made from the app core's command table (and checked against the desktop's
//! Tauri handler list), so a command cannot be missing from it. `UPDATE_DOCS=1 cargo test -p clipkit-server --test docs` rewrites it.

use std::collections::BTreeSet;
use std::path::PathBuf;

use clipkit_server::dispatch::{camel_case, SHARED};

const BEGIN: &str = "<!-- commands:begin (made by crates/server/tests/docs.rs; do not edit by hand) -->";
const END: &str = "<!-- commands:end -->";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tidy(rust_type: &str) -> String {
    let mut text = rust_type.replace("$crate :: ty :: ", "").replace("$crate::ty::", "").replace(" :: ", "::");
    for (from, to) in [(" < ", "<"), (" <", "<"), ("< ", "<"), (" >", ">"), ("& 'static ", "&'static "), (" ,", ","), ("( )", "()")] {
        text = text.replace(from, to);
    }
    text
}

const DESKTOP_NOTES: &[(&str, &str)] = &[
    ("allow_picture", "lets the desktop window open one picture file; the web app serves pictures from its own folders (upload one with `/api/upload`)"),
    ("check_for_update", "the desktop app's own updater"),
    ("copy_text", "the Mac's clipboard; the browser has its own (`navigator.clipboard`)"),
    ("install_update", "the desktop app's own updater"),
    ("open_logs_folder", "opens Finder; use `recent_logs` or `send_report`"),
    ("open_sign_in", "opens Terminal on the Mac; sign in to the thinking model on the machine the server runs on"),
    ("open_url", "opens the Mac's browser; the browser opens links itself"),
    ("save_cover", "writes to a path chosen in a native save dialog; use `make_cover` and download the picture from `/api/file?...&download=1`"),
    ("show_in_finder", "opens Finder"),
    ("ui_probe_report", "the desktop window's test probe"),
    ("update_status", "the desktop app's own updater"),
];

fn generated() -> String {
    let mut out = String::new();
    out.push_str("### Commands\n\nAll are `POST /api/cmd/{name}`. Arguments are the JSON object's keys (`camelCase` or `snake_case`); a type written `Option<T>` may be left out. Types are the Rust types of the app core (`crates/app`, `crates/engine`, `crates/instagram`); they serialize exactly as the desktop app's commands do.\n\n");
    out.push_str("| Command | Arguments | Returns |\n|---|---|---|\n");
    let mut shared: Vec<_> = SHARED.to_vec();
    shared.sort_by_key(|entry| entry.0);
    for (name, args, ret) in &shared {
        let args = if args.is_empty() { "none".to_string() } else { args.iter().map(|(arg, ty)| format!("`{}`: `{}`", camel_case(arg), tidy(ty))).collect::<Vec<_>>().join(", ") };
        out.push_str(&format!("| `{name}` | {args} | `{}` |\n", tidy(ret)));
    }
    out.push_str(&format!("\n### Not available in the web app\n\nThese answer `501` with the problem \"This is not available in the web app.\" ({} commands).\n\n| Command | Why |\n|---|---|\n", DESKTOP_NOTES.len()));
    for (name, why) in DESKTOP_NOTES {
        out.push_str(&format!("| `{name}` | {why} |\n"));
    }
    out
}

fn handler_list() -> BTreeSet<String> {
    let source = std::fs::read_to_string(repo().join("apps/desktop/src-tauri/src/lib.rs")).unwrap();
    let start = source.find("generate_handler![").expect("the handler list");
    let end = start + source[start..].find("])").unwrap();
    source[start..end].lines().filter_map(|line| line.trim().trim_end_matches(',').split("::").nth(1)).map(str::to_string).collect()
}

#[test]
fn every_command_of_the_desktop_is_in_the_table_or_marked_not_available() {
    let shared: BTreeSet<String> = SHARED.iter().map(|entry| entry.0.to_string()).collect();
    let desktop: BTreeSet<String> = clipkit_app::DESKTOP_ONLY.iter().map(|name| name.to_string()).collect();
    assert!(shared.is_disjoint(&desktop));
    let all: BTreeSet<String> = shared.union(&desktop).cloned().collect();
    assert_eq!(handler_list(), all, "the Tauri handler list and the web API's commands differ");
    let noted: BTreeSet<String> = DESKTOP_NOTES.iter().map(|note| note.0.to_string()).collect();
    assert_eq!(noted, desktop, "every command that is not available has a note in the docs");
}

#[test]
fn the_docs_list_every_command() {
    let path = repo().join("docs/web-api.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let (start, end) = (text.find(BEGIN).expect("begin marker") + BEGIN.len(), text.find(END).expect("end marker"));
    let wanted = format!("\n{}\n", generated().trim_end());
    if std::env::var_os("UPDATE_DOCS").is_some() {
        std::fs::write(&path, format!("{}{}{}", &text[..start], wanted, &text[end..])).unwrap();
    } else {
        assert_eq!(&text[start..end], wanted, "docs/web-api.md is out of date: run UPDATE_DOCS=1 cargo test -p clipkit-server --test docs");
    }
}
