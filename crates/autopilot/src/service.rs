//! Running as a background service: a launchd "LaunchAgent" of the user, which starts when they log in, is restarted if it stops with a
//! failure, and writes its output to `~/Library/Logs/Clipkit Autopilot`. A user agent (not a system daemon) is what lets it use the
//! user's Keychain and the Claude Code login.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

pub const LABEL: &str = "com.clipkit.autopilot";

pub struct Spec {
    pub exe: PathBuf,
    pub home: PathBuf,
    pub logs: PathBuf,
    /// The folder with the engine's programs (`tools`, `captions`): the installed app's `Resources`, or the repository's.
    pub resources: Option<PathBuf>,
    pub path: String,
}

pub fn plist_path() -> PathBuf {
    clipkit_engine::paths::user_home().join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The file launchd reads. No secret goes in it: the tokens are in the Keychain.
pub fn plist(spec: &Spec) -> String {
    let mut environment = vec![
        ("PATH", spec.path.clone()),
        ("HOME", clipkit_engine::paths::user_home().display().to_string()),
        ("CLIPKIT_HOME", spec.home.display().to_string()),
    ];
    if let Some(resources) = &spec.resources {
        environment.push(("CLIPKIT_RESOURCES", resources.display().to_string()));
    }
    let environment: String = environment.iter().map(|(key, value)| format!("        <key>{key}</key>\n        <string>{}</string>\n", escape(value))).collect();
    let out = spec.logs.join("service.out.log");
    let err = spec.logs.join("service.err.log");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
        <string>run</string>
    </array>
    <key>EnvironmentVariables</key>
    <dict>
{environment}    </dict>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <dict>
        <key>SuccessfulExit</key>
        <false/>
    </dict>
    <key>ThrottleInterval</key>
    <integer>15</integer>
    <key>ProcessType</key>
    <string>Background</string>
    <key>StandardOutPath</key>
    <string>{out}</string>
    <key>StandardErrorPath</key>
    <string>{err}</string>
</dict>
</plist>
"#,
        exe = escape(&spec.exe.display().to_string()),
        out = escape(&out.display().to_string()),
        err = escape(&err.display().to_string()),
    )
}

fn user_id() -> Result<String> {
    let out = Command::new("/usr/bin/id").arg("-u").output().context("could not ask the Mac who you are")?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn launchctl(args: &[&str]) -> Result<std::process::Output> {
    Command::new("/bin/launchctl").args(args).output().context("could not run launchctl")
}

/// The engine's programs: `CLIPKIT_RESOURCES` when it is set, the installed app's, or this repository's (when run from a build in it).
pub fn find_resources(exe: &Path) -> Option<PathBuf> {
    let has_tools = |dir: &Path| dir.join("tools").is_dir();
    if let Some(dir) = std::env::var_os("CLIPKIT_RESOURCES").map(PathBuf::from).filter(|dir| has_tools(dir)) {
        return Some(dir);
    }
    let app = PathBuf::from(format!("/Applications/{}.app/Contents/Resources", clipkit_engine::brand::name()));
    if has_tools(&app) {
        return Some(app);
    }
    exe.ancestors().map(|dir| dir.join("apps/desktop/src-tauri/resources")).find(|dir| has_tools(dir))
}

pub fn install(spec: &Spec) -> Result<PathBuf> {
    let file = plist_path();
    std::fs::create_dir_all(&spec.logs)?;
    clipkit_engine::paths::write_atomic(&file, &plist(spec)).with_context(|| format!("could not write {}", file.display()))?;
    let domain = format!("gui/{}", user_id()?);
    // Stop an older copy first; it is fine if there was none.
    let _ = launchctl(&["bootout", &format!("{domain}/{LABEL}")]);
    let booted = launchctl(&["bootstrap", &domain, &file.display().to_string()])?;
    if !booted.status.success() {
        bail!("launchctl could not start the service: {}", String::from_utf8_lossy(&booted.stderr).trim());
    }
    let _ = launchctl(&["enable", &format!("{domain}/{LABEL}")]);
    let _ = launchctl(&["kickstart", "-k", &format!("{domain}/{LABEL}")]);
    Ok(file)
}

pub fn uninstall() -> Result<bool> {
    let file = plist_path();
    let domain = format!("gui/{}", user_id()?);
    let stopped = launchctl(&["bootout", &format!("{domain}/{LABEL}")]).is_ok_and(|out| out.status.success());
    let existed = file.exists();
    if existed {
        std::fs::remove_file(&file)?;
    }
    Ok(stopped || existed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_file_restarts_on_a_crash_and_holds_no_secret() {
        let text = plist(&Spec {
            exe: "/Users/me/bin/clipkit-autopilot".into(),
            home: "/Users/me/Library/Application Support/Clipkit Autopilot".into(),
            logs: "/Users/me/Library/Logs/Clipkit Autopilot".into(),
            resources: Some("/Applications/Clipkit.app/Contents/Resources".into()),
            path: "/opt/homebrew/bin:/usr/bin:/bin".into(),
        });
        assert!(text.contains("<string>com.clipkit.autopilot</string>"));
        assert!(text.contains("<key>SuccessfulExit</key>\n        <false/>"), "restarts after a failure");
        assert!(text.contains("<string>run</string>"));
        assert!(text.contains("CLIPKIT_HOME"));
        assert!(text.contains("Application Support/Clipkit Autopilot"));
        assert!(text.contains("service.err.log"));
        assert!(!text.to_lowercase().contains("token"), "no secret, and not even the word");
        // The file is well-formed enough for plutil.
        let dir = std::env::temp_dir().join(format!("autopilot-plist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.plist");
        std::fs::write(&file, &text).unwrap();
        if let Ok(out) = Command::new("/usr/bin/plutil").args(["-lint"]).arg(&file).output() {
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_path_with_a_character_xml_dislikes_is_escaped() {
        assert_eq!(escape("a&b<c>"), "a&amp;b&lt;c&gt;");
    }
}
