//! Adds Tables to the desktop apps that can use its tools, by editing the settings file where each
//! lists its MCP servers. Everything else in those files is left as it was.

use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rune::{AppHandle, Image, ImageCache};
use serde_json::{Map, Value as Json, json};
use toml_edit::{Array, DocumentMut, Item, Table, value};

use crate::app::App;

/// What Tables is called in their lists of servers.
const NAME: &str = "tables";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Claude,
    ChatGpt,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::ChatGpt => "ChatGPT",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Claude => "Not connected",
            Self::ChatGpt => "Also connects Codex",
        }
    }

    /// An earlier ChatGPT app has the same name and no servers of its own, so the name alone
    /// doesn't tell.
    fn bundle_id(self) -> &'static str {
        match self {
            Self::Claude => "com.anthropic.claudefordesktop",
            Self::ChatGpt => "com.openai.codex",
        }
    }

    fn settings(self, home: &Path) -> PathBuf {
        home.join(match self {
            Self::Claude => "Library/Application Support/Claude/claude_desktop_config.json",
            Self::ChatGpt => ".codex/config.toml",
        })
    }

    fn is_connected(self, text: &str, exe: &str) -> Result<bool, String> {
        Ok(match self {
            Self::Claude => {
                let server = &json_settings(text)?["mcpServers"][NAME];
                claude_command(server) == Some(exe)
            }
            Self::ChatGpt => {
                let doc = toml_settings(text)?;
                let server = doc.get("mcp_servers").and_then(|s| s.get(NAME));
                server.is_some_and(|s| {
                    codex_command(s) == Some(exe)
                        && s.get("enabled").and_then(Item::as_bool) != Some(false)
                })
            }
        })
    }

    /// The settings with Tables at `exe` added, or taken out.
    fn edit(self, text: &str, exe: &str, on: bool) -> Result<String, String> {
        let odd = || {
            format!(
                "{}’s settings list servers in a way Tables can’t edit",
                self.name()
            )
        };
        match self {
            Self::Claude => {
                let mut all = json_settings(text)?;
                let servers = (all.as_object_mut().ok_or_else(odd)?)
                    .entry("mcpServers")
                    .or_insert_with(|| json!({}));
                let servers = servers.as_object_mut().ok_or_else(odd)?;
                if let Some(server) = servers.get(NAME) {
                    self.check_ours(claude_command(server), exe, on)?;
                } else if !on {
                    return Ok(text.into());
                }
                if on {
                    let server = servers.entry(NAME).or_insert_with(|| json!({}));
                    let server = server.as_object_mut().ok_or_else(odd)?;
                    server.insert("command".into(), exe.into());
                    server.insert("args".into(), json!(["mcp"]));
                } else {
                    servers.shift_remove(NAME);
                }
                serde_json::to_string_pretty(&all).map_err(|e| e.to_string())
            }
            Self::ChatGpt => {
                let mut doc = toml_settings(text)?;
                let servers = doc.entry("mcp_servers").or_insert_with(|| {
                    let mut table = Table::new();
                    table.set_implicit(true);
                    Item::Table(table)
                });
                let servers = servers.as_table_like_mut().ok_or_else(odd)?;
                if let Some(server) = servers.get(NAME) {
                    self.check_ours(codex_command(server), exe, on)?;
                } else if !on {
                    return Ok(text.into());
                }
                if on {
                    let server = servers.entry(NAME).or_insert_with(toml_edit::table);
                    let server = server.as_table_like_mut().ok_or_else(odd)?;
                    server.insert("command", value(exe));
                    server.insert("args", value(Array::from_iter(["mcp"])));
                    server.remove("enabled");
                } else {
                    servers.remove(NAME);
                }
                Ok(doc.to_string())
            }
        }
    }

    /// Refuses to replace somebody else's server that has the same name.
    fn check_ours(self, command: Option<&str>, exe: &str, on: bool) -> Result<(), String> {
        // Reconnecting can repair a moved bundle. Disconnect only the current executable.
        let ours = command.is_some_and(|c| {
            let path = Path::new(c);
            c == exe
                || (on && path.is_absolute() && path.ends_with("Tables.app/Contents/MacOS/Tables"))
        });
        if ours {
            Ok(())
        } else {
            Err(format!(
                "{} already has another server named “tables”",
                self.name()
            ))
        }
    }
}

fn claude_command(server: &Json) -> Option<&str> {
    if server.get("url").is_some() || server["args"] != json!(["mcp"]) {
        return None;
    }
    server.get("command")?.as_str()
}

fn codex_command(server: &Item) -> Option<&str> {
    let args = server.get("args")?.as_array()?;
    if server.get("url").is_some() || args.len() != 1 || args.get(0)?.as_str()? != "mcp" {
        return None;
    }
    server.get("command")?.as_str()
}

fn json_settings(text: &str) -> Result<Json, String> {
    if text.trim().is_empty() {
        return Ok(Json::Object(Map::new()));
    }
    serde_json::from_str(text).map_err(|_| "Its settings file has a mistake in it".into())
}

fn toml_settings(text: &str) -> Result<DocumentMut, String> {
    (text.parse()).map_err(|_| "Its settings file has a mistake in it".into())
}

/// An app found on this Mac.
pub struct Agent {
    pub kind: Kind,
    pub icon: Option<Image>,
    /// Whether it has Tables, or why that can't be read or changed.
    pub state: Result<bool, String>,
    /// Changed since Tables opened. The app reads its settings only as it starts.
    pub changed: bool,
}

impl Agent {
    pub fn is_connected(&self) -> bool {
        self.state == Ok(true)
    }
}

#[derive(Default)]
pub struct Connect {
    pub agents: Vec<Agent>,
    home: PathBuf,
    /// Folders that apps are in.
    apps: Vec<PathBuf>,
    /// This program, as the apps are to start it.
    exe: PathBuf,
    icons: Option<ImageCache>,
}

/// Looks for the apps once the window is up.
pub fn start(app: AppHandle<App>) {
    let (Some(home), Ok(exe)) = (std::env::home_dir(), std::env::current_exe()) else {
        return;
    };
    let redraw = app.clone();
    app.update(move |app, _| {
        let apps = vec!["/Applications".into(), home.join("Applications")];
        app.connect = Connect::new(home, apps, exe);
        app.connect.icons = Some(ImageCache::new(Arc::new(move || redraw.update(|_, _| {}))));
        app.connect.look();
    });
}

impl Connect {
    pub fn new(home: PathBuf, apps: Vec<PathBuf>, exe: PathBuf) -> Self {
        Self {
            home,
            apps,
            exe,
            ..Self::default()
        }
    }

    /// Finds the apps, and whether each has Tables now.
    pub fn look(&mut self) {
        let before = std::mem::take(&mut self.agents);
        for kind in [Kind::Claude, Kind::ChatGpt] {
            let bundle = (self.apps.iter())
                .map(|dir| dir.join(kind.name()).with_extension("app"))
                .find(|bundle| {
                    fs::read(bundle.join("Contents/Info.plist"))
                        .is_ok_and(|p| String::from_utf8_lossy(&p).contains(kind.bundle_id()))
                });
            let Some(bundle) = bundle else { continue };
            self.agents.push(Agent {
                kind,
                icon: (self.icons.as_ref()).map(|c| c.app_icon(bundle, 32.0)),
                state: read(&kind.settings(&self.home))
                    .and_then(|text| kind.is_connected(&text, &self.exe.to_string_lossy())),
                changed: before.iter().any(|a| a.kind == kind && a.changed),
            });
        }
    }

    /// Adds Tables to an app, or takes it out.
    pub fn set(&mut self, kind: Kind, on: bool) {
        let done = self.write(kind, on);
        self.look();
        if let Some(agent) = self.agents.iter_mut().find(|a| a.kind == kind) {
            match done {
                Ok(()) => agent.changed = true,
                Err(why) => agent.state = Err(why),
            }
        }
    }

    fn write(&self, kind: Kind, on: bool) -> Result<(), String> {
        let exe = self.exe.to_string_lossy();
        if on {
            check_installed(&exe)?;
        }
        let path = kind.settings(&self.home);
        let current = read(&path)?;
        let text = kind.edit(&current, &exe, on)?;
        if current == text {
            return Ok(());
        }
        replace(&path, &text).map_err(|e| format!("Couldn’t save its settings: {e}"))
    }
}

/// Refuses a place the app won't stay in. macOS runs a fresh download from a passing copy, and a
/// disk image goes away.
pub fn check_installed(path: &str) -> Result<(), String> {
    if path.contains("/AppTranslocation/") || path.starts_with("/Volumes/") {
        return Err("Move Tables to your Applications folder first, then open it again".into());
    }
    Ok(())
}

/// A settings file's text. An app that has never been opened may not have one.
fn read(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        text => text.map_err(|e| format!("Couldn’t read its settings: {e}")),
    }
}

/// Swaps in a finished file with the permissions the old one had, since these can hold keys.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    // A link, as people who sync their settings have, stays one.
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mode = fs::metadata(&path).map_or(0o600, |m| m.permissions().mode());
    let part = path.with_file_name(format!(".tables-{}.tmp", std::process::id()));
    let write = || {
        let mut options = OpenOptions::new();
        let mut file = options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)?;
        file.write_all(text.as_bytes())?;
        file.set_permissions(Permissions::from_mode(mode))?;
        file.sync_all()?;
        fs::rename(&part, &path)
    };
    write().inspect_err(|_| drop(fs::remove_file(&part)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/Applications/Tables.app/Contents/MacOS/Tables";

    #[test]
    fn connecting_and_disconnecting_leave_other_settings_as_they_were() {
        let claude = r#"{
  "zoom": 1.25,
  "mcpServers": {
    "zed": {
      "command": "npx",
      "env": {
        "KEY": "x"
      }
    },
    "alpha": {
      "command": "a"
    }
  },
  "alwaysOnTop": true
}"#;
        let codex = "# mine\nmodel = \"o\" # best\n\n[mcp_servers.zed]\ncommand = 'npx'\n\n[projects.\"/a\"]\ntrust_level = \"trusted\"\n";
        for (kind, text) in [(Kind::Claude, claude), (Kind::ChatGpt, codex)] {
            assert_eq!(kind.is_connected(text, EXE), Ok(false));
            let on = kind.edit(text, EXE, true).unwrap();
            assert_eq!(kind.is_connected(&on, EXE), Ok(true));
            assert_eq!(kind.is_connected(&on, "/elsewhere/Tables"), Ok(false));
            assert_eq!(kind.edit(&on, EXE, true).unwrap(), on);
            assert_eq!(kind.edit(&on, EXE, false).unwrap(), text);
            let renamed = "/bin/tables-preview";
            let on = kind.edit(text, renamed, true).unwrap();
            assert_eq!(kind.edit(&on, renamed, false).unwrap(), text);
        }
    }

    #[test]
    fn a_moved_or_switched_off_tables_is_put_right() {
        let old = "[mcp_servers.tables]\ncommand = \"/old/Tables.app/Contents/MacOS/Tables\"\nargs = [\"mcp\"]\nenabled = false\nstartup_timeout_sec = 9\n";
        assert!(Kind::ChatGpt.edit(old, EXE, false).is_err());
        let new = Kind::ChatGpt.edit(old, EXE, true).unwrap();
        assert_eq!(Kind::ChatGpt.is_connected(&new, EXE), Ok(true));
        assert!(new.contains("startup_timeout_sec = 9"));
    }

    #[test]
    fn settings_it_cannot_follow_are_refused() {
        let other = r#"{"mcpServers": {"tables": {"command": "/bin/sql"}}}"#;
        let remote = r#"{"mcpServers":{"tables":{"url":"https://example.invalid/"}}}"#;
        let unrelated = "[mcp_servers.tables]\ncommand = 'tables'\nargs = ['serve']\n";
        let relative = "[mcp_servers.tables]\ncommand = './tables'\nargs = ['mcp']\n";
        let url = "[mcp_servers.tables]\nurl = 'https://example.invalid/'\n";
        for (kind, text) in [
            (Kind::Claude, other),
            (Kind::Claude, remote),
            (Kind::ChatGpt, unrelated),
            (Kind::ChatGpt, relative),
            (Kind::ChatGpt, url),
        ] {
            assert!(kind.edit(text, EXE, true).is_err());
            assert!(kind.edit(text, EXE, false).is_err());
        }
        assert!(Kind::Claude.edit("{oops", EXE, true).is_err());
        assert!(
            Kind::Claude
                .edit(r#"{"mcpServers": []}"#, EXE, true)
                .is_err()
        );
        assert!(Kind::ChatGpt.edit("mcp_servers = 3", EXE, true).is_err());
        assert!(Kind::ChatGpt.edit("a = = 1", EXE, true).is_err());
    }
}
