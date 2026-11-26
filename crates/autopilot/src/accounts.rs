//! Connecting Instagram pages: `clipkit-autopilot accounts add` asks for what is needed, one thing at a time, and never shows a secret as it
//! is typed. Only Meta's official login is used: the founder pastes a token Meta gave them; no password is ever asked for.

use std::io::{BufRead, Write};

use anyhow::{bail, Result};

use crate::config::Config;
use crate::ig::{Graph, PageInfo};
use crate::secrets::{instagram_account, Secrets, META_APP_SECRET_ACCOUNT};
use crate::store::{Account, Store};

/// Asks questions and reads answers. A secret is read with the terminal's echo turned off.
pub struct Prompter<R: BufRead, W: Write> {
    pub input: R,
    pub out: W,
    pub hide_secrets: bool,
}

impl<R: BufRead, W: Write> Prompter<R, W> {
    pub fn say(&mut self, text: &str) {
        let _ = writeln!(self.out, "{text}");
    }

    pub fn ask(&mut self, label: &str) -> Result<String> {
        write!(self.out, "{label} ")?;
        self.out.flush()?;
        let mut line = String::new();
        if self.input.read_line(&mut line)? == 0 {
            bail!("Nothing more to read: stopped.");
        }
        Ok(line.trim().to_string())
    }

    pub fn ask_secret(&mut self, label: &str) -> Result<String> {
        let echo = |on: bool| {
            let _ = std::process::Command::new("/bin/stty").arg(if on { "echo" } else { "-echo" }).status();
        };
        if self.hide_secrets {
            echo(false);
        }
        let answer = self.ask(&format!("{label} (it will not show as you type):"));
        if self.hide_secrets {
            echo(true);
            let _ = writeln!(self.out);
        }
        answer
    }
}

/// A page's name as it is kept: short, and safe in a Keychain account name and in a button.
pub fn clean_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 24 || name.chars().any(|c| c.is_control() || matches!(c, ':' | '"' | '\'' | '\\')) {
        bail!("A page's name is 1 to 24 characters, for example \"Podcast Page\" (no quotes or colons).");
    }
    Ok(name.to_string())
}

/// Keeps a connected page: its details in the database and its token in the Keychain. Turns the practice page off.
pub fn save(store: &Store, secrets: &Secrets, name: &str, kind: &str, ig_user_id: &str, page_id: Option<&str>, token: &str, expires_at: Option<i64>) -> Result<()> {
    let name = clean_name(name)?;
    if !matches!(kind, "podcast" | "gaming") {
        bail!("The kind is podcast or gaming.");
    }
    if ig_user_id.is_empty() || !ig_user_id.chars().all(|c| c.is_ascii_digit()) {
        bail!("An Instagram account id is a long number.");
    }
    secrets.set(&instagram_account(&name), token)?;
    store.add_account(&Account {
        name: name.clone(),
        kind: kind.to_string(),
        live: true,
        ig_user_id: Some(ig_user_id.to_string()),
        page_id: page_id.map(str::to_string),
        token_expires_at: expires_at,
        enabled: true,
    })?;
    // Once a real page exists the practice page is put away.
    for account in store.all_accounts()?.into_iter().filter(|account| !account.live) {
        store.set_enabled(&account.name, false)?;
    }
    Ok(())
}

fn ask_kind<R: BufRead, W: Write>(prompt: &mut Prompter<R, W>) -> Result<String> {
    loop {
        let answer = prompt.ask("What does this page post? Type podcast or gaming:")?.to_lowercase();
        if matches!(answer.as_str(), "podcast" | "gaming") {
            return Ok(answer);
        }
        prompt.say("Please type exactly: podcast or gaming.");
    }
}

/// The whole `accounts add` conversation.
pub fn add<R: BufRead, W: Write>(prompt: &mut Prompter<R, W>, store: &Store, secrets: &Secrets, config: &mut Config, home: &std::path::Path, graph: &Graph) -> Result<()> {
    prompt.say("Connect an Instagram page.\nYou need: the page is an Instagram Creator account linked to a Facebook Page (see docs/autopilot.md, section \"Connect Instagram\").\n");
    prompt.say("How do you want to connect it?\n  1) Paste a Facebook login token — I look up your pages for you (recommended)\n  2) Paste the page's own token and its Instagram account number");
    let way = prompt.ask("Type 1 or 2:")?;
    if way == "2" {
        let name = clean_name(&prompt.ask("A name for this page (for example Podcast Page):")?)?;
        let kind = ask_kind(prompt)?;
        let ig = prompt.ask("The Instagram account number (the long number, called Instagram Business Account ID):")?;
        let page = prompt.ask("The Facebook Page number (optional, press Enter to skip):")?;
        let token = prompt.ask_secret("Paste the page access token")?;
        save(store, secrets, &name, &kind, &ig, Some(page.as_str()).filter(|page| !page.is_empty()), &token, None)?;
        return finish(prompt, store, secrets, graph, &name);
    }
    // Way 1: the Meta app's id and secret turn a short login into a long one.
    let app_id = match &config.meta_app_id {
        Some(id) => id.clone(),
        None => {
            let id = prompt.ask("Your Meta app's App ID (Meta for Developers → your app → Settings → Basic):")?;
            config.meta_app_id = Some(id.clone());
            config.save(home)?;
            id
        }
    };
    let app_secret = match secrets.get(META_APP_SECRET_ACCOUNT) {
        Some(secret) => secret,
        None => {
            let secret = prompt.ask_secret("Your Meta app's App Secret (same page, press Show)")?;
            secrets.set(META_APP_SECRET_ACCOUNT, &secret)?;
            secret
        }
    };
    let short = prompt.ask_secret("Paste the Facebook login token (from the Graph API Explorer, with the Instagram permissions ticked)")?;
    let long = graph.long_lived_user_token(&app_id, &app_secret, &short).map_err(|failure| anyhow::anyhow!("{}", failure.message()))?;
    let pages = graph.pages(&long).map_err(|failure| anyhow::anyhow!("{}", failure.message()))?;
    if pages.is_empty() {
        bail!("Meta shows no Facebook Page with an Instagram account linked to it for this login. Check the permissions ticked in the Explorer, and that each Instagram page is linked to a Facebook Page.");
    }
    loop {
        prompt.say("\nPages found:");
        for (number, page) in pages.iter().enumerate() {
            prompt.say(&format!("  {}) {} — Instagram @{}", number + 1, page.page_name, page.ig_username));
        }
        let chosen = prompt.ask("Which one do you want to connect now? Type its number:")?;
        let Some(page) = chosen.parse::<usize>().ok().and_then(|number| pages.get(number.wrapping_sub(1))) else {
            prompt.say("That is not one of the numbers.");
            continue;
        };
        connect_found(prompt, store, secrets, graph, page, (&app_id, &app_secret))?;
        let more = prompt.ask("Connect another page from this list? (y/N):")?;
        if !more.to_lowercase().starts_with('y') {
            return Ok(());
        }
    }
}

fn connect_found<R: BufRead, W: Write>(prompt: &mut Prompter<R, W>, store: &Store, secrets: &Secrets, graph: &Graph, page: &PageInfo, app: (&str, &str)) -> Result<()> {
    let name = clean_name(&prompt.ask(&format!("A name for @{} (for example Podcast Page):", page.ig_username))?)?;
    let kind = ask_kind(prompt)?;
    // A Facebook Page's own token does not expire; when Meta says it does, the day is kept so that the doctor can warn.
    let expires = graph.token_expiry(app.0, app.1, &page.page_token).unwrap_or(None);
    save(store, secrets, &name, &kind, &page.ig_user_id, Some(&page.page_id), &page.page_token, expires)?;
    finish(prompt, store, secrets, graph, &name)
}

fn finish<R: BufRead, W: Write>(prompt: &mut Prompter<R, W>, store: &Store, _secrets: &Secrets, graph: &Graph, name: &str) -> Result<()> {
    use crate::ig::Publisher;
    let Some(account) = store.account(name)? else { bail!("the page was not saved") };
    match graph.who(&account) {
        Ok(user) => prompt.say(&format!("Connected: \"{name}\" is Instagram @{user}. It is saved (the login is in the Keychain).")),
        Err(failure) => prompt.say(&format!("Saved \"{name}\", but I could not check the login just now: {}\nRun `clipkit-autopilot doctor` to check again.", failure.message())),
    }
    Ok(())
}
