//! What the window may ask the Mac to open, and where the window itself may go.
//!
//! The window only ever shows the app's own pages, but everything it asks for (a link to open, a folder to show) is checked here
//! as if a page of someone else's could ask: a link is a plain `https` address, a path is shown in Finder and never run, and the
//! window cannot be sent to another site.

use std::path::{Path, PathBuf};

use clipkit_engine::problem::{Code, Problem};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Runtime, Url};

/// A web address that may be opened in the browser: `https`, no spaces or control characters, no name and password in front of
/// the host. (Not `file:`, `ssh:`, `smb:` or an app's own scheme, which `open` would hand to the app that owns it.)
pub fn check_web_address(url: &str) -> Result<(), Problem> {
    let plain = url.len() <= 2048 && !url.chars().any(|c| c.is_control() || c.is_whitespace());
    let parsed = Url::parse(url).ok().filter(|parsed| {
        parsed.scheme() == "https"
            && parsed.host_str().is_some_and(|host| !host.is_empty())
            && parsed.username().is_empty()
            && parsed.password().is_none()
    });
    match (plain, parsed) {
        (true, Some(_)) => Ok(()),
        _ => Err(Problem::new(
            Code::BadInput,
            "Only secure web addresses (https) can be opened.",
        )
        .detail(url.chars().take(200).collect::<String>())),
    }
}

/// How `/usr/bin/open` is asked to show `path`, and whether the folder may be made first.
#[derive(Debug, PartialEq)]
pub struct FinderPlan {
    /// A folder is opened; anything else (a file, an app, a script, a package: `open` would run or install it) is only revealed.
    pub reveal: bool,
    pub create: bool,
}

/// Decides how to show `path` in Finder. `roots` are the folders the app keeps its own things in, the only ones it makes.
pub fn finder_plan(path: &Path, roots: &[PathBuf]) -> Result<FinderPlan, Problem> {
    let refuse = |why: &str| {
        Problem::new(Code::BadInput, "That cannot be shown in Finder.")
            .detail(format!("{why}: {}", path.display()))
    };
    // A full path: a relative one that starts with a dash would be one of `open`'s options.
    if !path.is_absolute() || path.as_os_str().to_string_lossy().contains('\0') {
        return Err(refuse("not a full path"));
    }
    if path
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return Err(refuse("it goes up through .."));
    }
    let inside_a_root = roots.iter().any(|root| path.starts_with(root));
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(FinderPlan {
            reveal: path.extension().is_some(),
            create: false,
        }),
        Ok(_) => Ok(FinderPlan {
            reveal: true,
            create: false,
        }),
        // Not there yet: made when it is one of the app's own folders, and nothing else is ever made.
        Err(_) if inside_a_root && path.extension().is_none() => Ok(FinderPlan {
            reveal: false,
            create: true,
        }),
        Err(_) => Err(refuse("there is nothing there")),
    }
}

/// The window may only be at the app's own pages (and the local development server in a development build).
pub fn is_app_page(url: &Url, development: bool) -> bool {
    match url.scheme() {
        "tauri" | "about" => true,
        "http" | "https" => {
            url.host_str() == Some("tauri.localhost")
                || (development && matches!(url.host_str(), Some("localhost" | "127.0.0.1")))
        }
        _ => false,
    }
}

/// A plugin that refuses every move of the window to a page that is not the app's own.
pub fn keep_to_the_app<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("clipkit-guard")
        .on_navigation(|_, url| is_app_page(url, cfg!(debug_assertions)))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_https_address_is_opened() {
        for good in [
            "https://console.deepgram.com/signup",
            "https://platform.openai.com/api-keys",
            "https://openrouter.ai/keys",
        ] {
            assert!(check_web_address(good).is_ok(), "{good}");
        }
        for bad in [
            "http://example.com",
            "file:///Applications/Calculator.app",
            "ssh://evil.example",
            "smb://evil.example/share",
            "x-apple.systempreferences:com.apple.preference.security",
            "javascript:alert(1)",
            "https://user:pass@example.com/",
            "https://example.com/a b",
            "https://example.com/\n--help",
            "-a Calculator",
            "--args",
            "https://",
            "",
        ] {
            assert!(check_web_address(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn finder_shows_files_and_never_runs_them() {
        let home = crate::guard::tests::scratch("finder");
        let (folder, script, app) = (
            home.join("Movies"),
            home.join("run.command"),
            home.join("Thing.app"),
        );
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(&script, "#!/bin/sh\n").unwrap();
        let roots = [home.join("Library/Clipkit")];
        assert_eq!(
            finder_plan(&folder, &roots).unwrap(),
            FinderPlan {
                reveal: false,
                create: false
            }
        );
        assert_eq!(
            finder_plan(&script, &roots).unwrap(),
            FinderPlan {
                reveal: true,
                create: false
            },
            "a script is revealed, not opened (opening it runs it in Terminal)"
        );
        assert_eq!(
            finder_plan(&app, &roots).unwrap(),
            FinderPlan {
                reveal: true,
                create: false
            },
            "an app is revealed, not launched"
        );
        // The app's own folder that is not there yet is made; anywhere else is not.
        assert_eq!(
            finder_plan(&home.join("Library/Clipkit/models"), &roots).unwrap(),
            FinderPlan {
                reveal: false,
                create: true
            }
        );
        for bad in [
            "relative/folder",
            "-a",
            "--reveal",
            "/nowhere/at/all",
            "../../etc",
        ] {
            assert!(finder_plan(Path::new(bad), &roots).is_err(), "{bad}");
        }
        assert!(finder_plan(&home.join("Library/Clipkit/../../etc/x"), &roots).is_err());
    }

    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("clipkit-guard-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_window_cannot_be_sent_to_another_site() {
        let page = |text: &str| Url::parse(text).unwrap();
        for ok in [
            "tauri://localhost/",
            "tauri://localhost/index.html",
            "about:blank",
            "http://tauri.localhost/",
        ] {
            assert!(is_app_page(&page(ok), false), "{ok}");
        }
        for bad in [
            "https://evil.example/",
            "http://localhost:1420/",
            "file:///etc/passwd",
            "http://tauri.localhost.evil.example/",
            "javascript:alert(1)",
            "data:text/html,<script>1</script>",
        ] {
            assert!(!is_app_page(&page(bad), false), "{bad}");
        }
        assert!(
            is_app_page(&page("http://localhost:1420/"), true),
            "the development server, in a development build"
        );
        assert!(!is_app_page(&page("https://evil.example/"), true));
    }
}
