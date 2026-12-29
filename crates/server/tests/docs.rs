//! `docs/web-api.md` lists every command. The list is made from the app core's command table so a command cannot be missing from it. `UPDATE_DOCS=1 cargo test -p clipkit-server --test docs` rewrites it.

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

fn generated() -> String {
    let mut out = String::new();
    out.push_str("### Commands\n\nAll are `POST /api/cmd/{name}`. Arguments are the JSON object's keys (`camelCase` or `snake_case`); a type written `Option<T>` may be left out. Types are the Rust types of the app core (`crates/app`, `crates/engine`, `crates/instagram`); they serialize as JSON.\n\n");
    out.push_str("| Command | Arguments | Returns |\n|---|---|---|\n");
    let mut shared: Vec<_> = SHARED.to_vec();
    shared.sort_by_key(|entry| entry.0);
    for (name, args, ret) in &shared {
        let args = if args.is_empty() { "none".to_string() } else { args.iter().map(|(arg, ty)| format!("`{}`: `{}`", camel_case(arg), tidy(ty))).collect::<Vec<_>>().join(", ") };
        out.push_str(&format!("| `{name}` | {args} | `{}` |\n", tidy(ret)));
    }
    out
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
