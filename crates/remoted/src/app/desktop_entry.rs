//! The installed app a guest names, by its desktop entry id: what it is called and the
//! program and arguments its `Exec` line runs, with no shell in between.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crownos_remote_rendezvous::AppId;

const GROUP: &str = "[Desktop Entry]";
const DEFAULT_DATA_DIRS: &str = "/usr/local/share:/usr/share";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DesktopEntry {
    pub(crate) name: String,
    pub(crate) program: String,
    pub(crate) arguments: Vec<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum EntryError {
    #[error("no app {0} is installed")]
    NotInstalled(String),
    #[error("{0} is not an app that opens a window")]
    NotLaunchable(String),
    #[error("the Exec line of {0} cannot be read")]
    BadExec(String),
}

/// Looks `id` up where the desktop entry specification says, the user's own entries first.
pub(crate) fn find(id: &AppId) -> Result<DesktopEntry, EntryError> {
    let file = format!("{}.desktop", id.as_str());
    let text = application_dirs()
        .into_iter()
        .find_map(|dir| std::fs::read_to_string(dir.join(&file)).ok())
        .ok_or_else(|| EntryError::NotInstalled(id.as_str().to_owned()))?;
    parse(id.as_str(), &text)
}

fn application_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")));
    let shared = std::env::var_os("XDG_DATA_DIRS")
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| OsString::from(DEFAULT_DATA_DIRS));
    home.into_iter()
        .chain(std::env::split_paths(&shared))
        .map(|dir| dir.join("applications"))
        .collect()
}

pub(crate) fn parse(id: &str, text: &str) -> Result<DesktopEntry, EntryError> {
    let not_launchable = || EntryError::NotLaunchable(id.to_owned());
    let mut in_group = false;
    let (mut name, mut exec) = (None, None);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_group = line == GROUP;
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| in_group) else {
            continue;
        };
        match (key.trim(), value.trim()) {
            ("Name", value) => name = Some(value.to_owned()),
            ("Exec", value) => exec = Some(value.to_owned()),
            ("Type", kind) if kind != "Application" => return Err(not_launchable()),
            ("Terminal" | "Hidden", "true") => return Err(not_launchable()),
            _ => {}
        }
    }
    let name = name.unwrap_or_else(|| id.to_owned());
    let exec = exec.ok_or_else(not_launchable)?;
    let mut words = split_exec(&exec, &name)
        .ok_or_else(|| EntryError::BadExec(id.to_owned()))?
        .into_iter();
    let program = words.next().ok_or_else(not_launchable)?;
    Ok(DesktopEntry {
        name,
        program,
        arguments: words.collect(),
    })
}

/// Splits an `Exec` value into words the way the specification quotes them, dropping the file
/// and URL field codes since a guest opens no files here. `None` for unbalanced quoting.
fn split_exec(exec: &str, name: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quoted = false;
    let mut characters = exec.chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => word.push(characters.next()?),
            ' ' | '\t' if !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            '%' => {
                match characters.next()? {
                    '%' => word.push('%'),
                    'c' => word.push_str(name),
                    _ => {}
                }
                started |= !word.is_empty();
            }
            other => {
                word.push(other);
                started = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if started {
        words.push(word);
    }
    Some(words)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const FILES: &str = "\
[Desktop Entry]
Name=Files
Exec=nautilus --new-window %U
Type=Application

[Desktop Action new-window]
Name=New Window
Exec=nautilus --other
";

    #[test]
    fn reads_the_main_group_only() {
        let entry = parse("org.gnome.Nautilus", FILES).unwrap();
        assert_eq!(entry.name, "Files");
        assert_eq!(entry.program, "nautilus");
        assert_eq!(entry.arguments, ["--new-window"]);
    }

    #[test]
    fn unquotes_like_the_specification() {
        let words = split_exec(r#""/opt/My App/run" --title "a \"b\"" %f 100%%"#, "App");
        assert_eq!(
            words.unwrap(),
            ["/opt/My App/run", "--title", "a \"b\"", "100%"]
        );
        assert_eq!(split_exec(r#"run "open"#, "App"), None);
    }

    #[test]
    fn refuses_terminal_apps_and_links() {
        let terminal = "[Desktop Entry]\nName=Top\nExec=htop\nTerminal=true\n";
        assert!(matches!(
            parse("htop", terminal),
            Err(EntryError::NotLaunchable(_))
        ));
        let link = "[Desktop Entry]\nName=Site\nType=Link\nURL=https://example.com\n";
        assert!(matches!(
            parse("site", link),
            Err(EntryError::NotLaunchable(_))
        ));
    }
}
