// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Where the `claude` program is.
//!
//! In order: the path the user set; the native installer's
//! `~/.local/bin/claude`; the old local install's `~/.claude/local/claude`;
//! Homebrew's `/opt/homebrew/bin/claude` and `/usr/local/bin/claude`; the
//! newest copy the VS Code extension carries, under
//! `~/.vscode/extensions/anthropic.claude-code-<version>-<platform>/resources/native-binary/claude`;
//! and last whatever `command -v claude` finds in a login shell, since an
//! app started from the Dock or Finder does not have the terminal's `PATH`.
//!
//! [`candidates`] and [`find_in`] take the home folder and the test for a
//! file being there as arguments, so they run against a made-up home.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The program's file name on this platform.
const PROGRAM: &str = if cfg!(windows) {
    "claude.exe"
} else {
    "claude"
};

/// Where an install puts it under the home folder.
const IN_HOME: [&str; 2] = [".local/bin", ".claude/local"];

/// Where a package manager puts it.
const SYSTEM: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// The VS Code extension's folders, under the home folder, and the start
/// of their names before the version.
const VSCODE_EXTENSIONS: &str = ".vscode/extensions";
const EXTENSION_PREFIX: &str = "anthropic.claude-code-";

/// Where the extension keeps the program, under its folder.
const NATIVE_BINARY: &str = "resources/native-binary";

/// How long the login shell may take to answer.
const SHELL_TIMEOUT: Duration = Duration::from_secs(10);

/// The `claude` to run: the first of [`candidates`] that is an executable
/// file, or else the one a login shell finds. `configured` is the path set
/// in Settings, if any; when it is not there, the search goes on, and says
/// so in the log. Blocks while the login shell runs, up to ten seconds.
pub fn find(configured: Option<&Path>) -> Option<PathBuf> {
    let home = std::env::home_dir();
    find_in(configured, home.as_deref(), &is_executable).or_else(login_shell)
}

/// The first of [`candidates`] for which `exists` holds, without the login
/// shell.
pub fn find_in(
    configured: Option<&Path>,
    home: Option<&Path>,
    exists: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if let Some(configured) = configured
        && !exists(configured)
    {
        log::warn!(
            "assistant: the Claude Code path set in Settings, {}, is not an executable file; looking elsewhere",
            configured.display()
        );
    }
    candidates(configured, home)
        .into_iter()
        .find(|path| exists(path))
}

/// Every place the program is looked for, in order, before the login
/// shell: `configured`, the install locations under `home` and on the
/// system, then the VS Code extension's copies, newest version first.
/// Reads the extensions folder under `home` to list them.
pub fn candidates(configured: Option<&Path>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = configured.map(Path::to_path_buf).into_iter().collect();
    if let Some(home) = home {
        found.extend(IN_HOME.iter().map(|dir| home.join(dir).join(PROGRAM)));
    }
    found.extend(SYSTEM.iter().map(|dir| Path::new(dir).join(PROGRAM)));
    if let Some(home) = home {
        found.extend(vscode_copies(&home.join(VSCODE_EXTENSIONS)));
    }
    found
}

/// The program inside each of the extension's folders under `extensions`,
/// newest version first, by number: 2.1.100 is newer than 2.1.99.
fn vscode_copies(extensions: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(extensions) else {
        return Vec::new();
    };
    let mut copies: Vec<(Vec<u64>, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let version = extension_version(entry.file_name().to_str()?)?;
            Some((version, entry.path().join(NATIVE_BINARY).join(PROGRAM)))
        })
        .collect();
    copies.sort_by(|a, b| {
        Reverse(&a.0)
            .cmp(&Reverse(&b.0))
            .then_with(|| a.1.cmp(&b.1))
    });
    copies.into_iter().map(|(_, path)| path).collect()
}

/// The version in an extension folder's name, as numbers:
/// `anthropic.claude-code-2.1.332-darwin-arm64` is `[2, 1, 332]`.
fn extension_version(name: &str) -> Option<Vec<u64>> {
    let rest = name.strip_prefix(EXTENSION_PREFIX)?;
    let version = rest.split('-').next()?;
    version.split('.').map(|part| part.parse().ok()).collect()
}

/// Whether `path` is a file this process can run.
pub fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

/// `command -v claude` in the user's login shell, `$SHELL -lc`: the `PATH`
/// a terminal would have.
#[cfg(unix)]
fn login_shell() -> Option<PathBuf> {
    let shell = std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".into());
    let mut command = std::process::Command::new(&shell);
    command
        .args(["-lc", "command -v claude"])
        .stdin(std::process::Stdio::null());
    let output = match crate::run::output_within(command, SHELL_TIMEOUT, "the login shell") {
        Ok(output) => output,
        Err(error) => {
            log::warn!("assistant: looking for claude in the login shell: {error}");
            return None;
        }
    };
    if !output.status.success() {
        return None;
    }
    shell_answer(&String::from_utf8_lossy(&output.stdout)).filter(|path| is_executable(path))
}

#[cfg(not(unix))]
fn login_shell() -> Option<PathBuf> {
    None
}

/// The path in what `command -v` printed: the last line that is an
/// absolute path, past anything a profile printed first. An alias or a
/// function is not a path.
#[cfg_attr(not(unix), allow(dead_code))]
fn shell_answer(stdout: &str) -> Option<PathBuf> {
    stdout
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| line.starts_with('/'))
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn extension(home: &Path, folder: &str) -> PathBuf {
        let path = home
            .join(VSCODE_EXTENSIONS)
            .join(folder)
            .join(NATIVE_BINARY)
            .join(PROGRAM);
        touch(&path);
        path
    }

    /// Only these paths exist.
    fn only(paths: &[PathBuf]) -> impl Fn(&Path) -> bool {
        let set: HashSet<PathBuf> = paths.iter().cloned().collect();
        move |path| set.contains(path)
    }

    #[test]
    fn the_order_is_settings_home_system_then_vscode() {
        let home = tempfile::tempdir().unwrap();
        let newest = extension(home.path(), "anthropic.claude-code-2.1.332-darwin-arm64");
        let set = Path::new("/somewhere/claude");
        let list = candidates(Some(set), Some(home.path()));
        assert_eq!(
            list,
            vec![
                set.to_path_buf(),
                home.path().join(".local/bin").join(PROGRAM),
                home.path().join(".claude/local").join(PROGRAM),
                Path::new("/opt/homebrew/bin").join(PROGRAM),
                Path::new("/usr/local/bin").join(PROGRAM),
                newest,
            ]
        );
    }

    #[test]
    fn the_first_that_exists_wins() {
        let home = tempfile::tempdir().unwrap();
        let local_bin = home.path().join(".local/bin").join(PROGRAM);
        let old_local = home.path().join(".claude/local").join(PROGRAM);
        let brew = Path::new("/opt/homebrew/bin").join(PROGRAM);
        let usr_local = Path::new("/usr/local/bin").join(PROGRAM);
        let set = PathBuf::from("/chosen/claude");
        let all = [
            set.clone(),
            local_bin.clone(),
            old_local.clone(),
            brew.clone(),
            usr_local.clone(),
        ];
        let home = Some(home.path());
        assert_eq!(find_in(Some(&set), home, &only(&all)), Some(set.clone()));
        assert_eq!(find_in(None, home, &only(&all)), Some(local_bin));
        assert_eq!(find_in(None, home, &only(&all[2..])), Some(old_local));
        assert_eq!(find_in(None, home, &only(&all[3..])), Some(brew));
        assert_eq!(find_in(None, home, &only(&all[4..])), Some(usr_local));
        assert_eq!(find_in(None, home, &only(&[])), None);
    }

    #[test]
    fn a_path_set_but_missing_falls_through() {
        let home = tempfile::tempdir().unwrap();
        let brew = Path::new("/opt/homebrew/bin").join(PROGRAM);
        let found = find_in(
            Some(Path::new("/gone/claude")),
            Some(home.path()),
            &only(std::slice::from_ref(&brew)),
        );
        assert_eq!(found, Some(brew));
    }

    #[test]
    fn the_newest_vscode_copy_by_number_not_by_text() {
        let home = tempfile::tempdir().unwrap();
        extension(home.path(), "anthropic.claude-code-2.1.99-darwin-arm64");
        let newest = extension(home.path(), "anthropic.claude-code-2.1.100-darwin-arm64");
        extension(home.path(), "anthropic.claude-code-2.0.999-darwin-arm64");
        // A newer folder, but without its program in it.
        std::fs::create_dir_all(
            home.path()
                .join(VSCODE_EXTENSIONS)
                .join("anthropic.claude-code-10.0.0-darwin-arm64"),
        )
        .unwrap();
        // Not the extension's, or not a version.
        extension(home.path(), "anthropic.claude-code-latest");
        extension(home.path(), "someone.claude-code-9.9.9");
        let found = find_in(None, Some(home.path()), &|path| is_executable(path));
        assert_eq!(found, Some(newest));
    }

    #[test]
    fn vscode_copies_are_listed_newest_first() {
        let home = tempfile::tempdir().unwrap();
        for version in ["2.1.330", "2.1.332", "2.1.9", "2.1.331", "2.2"] {
            extension(
                home.path(),
                &format!("anthropic.claude-code-{version}-darwin-arm64"),
            );
        }
        let versions: Vec<String> = vscode_copies(&home.path().join(VSCODE_EXTENSIONS))
            .iter()
            .map(|path| {
                let folder = path.ancestors().nth(3).unwrap().file_name().unwrap();
                folder.to_string_lossy().into_owned()
            })
            .collect();
        assert_eq!(
            versions,
            [
                "anthropic.claude-code-2.2-darwin-arm64",
                "anthropic.claude-code-2.1.332-darwin-arm64",
                "anthropic.claude-code-2.1.331-darwin-arm64",
                "anthropic.claude-code-2.1.330-darwin-arm64",
                "anthropic.claude-code-2.1.9-darwin-arm64",
            ]
        );
    }

    #[test]
    fn an_extension_folder_names_its_version() {
        assert_eq!(
            extension_version("anthropic.claude-code-2.1.332-darwin-arm64"),
            Some(vec![2, 1, 332])
        );
        assert_eq!(
            extension_version("anthropic.claude-code-2.1.332"),
            Some(vec![2, 1, 332])
        );
        assert_eq!(extension_version("anthropic.claude-code-latest"), None);
        assert_eq!(extension_version("anthropic.claude-code-2..1"), None);
        assert_eq!(extension_version("ms-python.python-2024.1.0"), None);
    }

    #[test]
    fn no_home_still_looks_on_the_system() {
        let list = candidates(None, None);
        assert_eq!(
            list,
            vec![
                Path::new("/opt/homebrew/bin").join(PROGRAM),
                Path::new("/usr/local/bin").join(PROGRAM),
            ]
        );
    }

    #[test]
    fn the_shells_answer_is_its_last_absolute_path() {
        assert_eq!(
            shell_answer("/Users/someone/.npm-global/bin/claude\n"),
            Some(PathBuf::from("/Users/someone/.npm-global/bin/claude"))
        );
        assert_eq!(
            shell_answer("Welcome to the machine\n/usr/local/bin/claude\n"),
            Some(PathBuf::from("/usr/local/bin/claude"))
        );
        assert_eq!(
            shell_answer("alias claude='~/.claude/local/claude'\n"),
            None
        );
        assert_eq!(shell_answer(""), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_run_is_not_executable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("claude");
        std::fs::write(&file, b"").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!is_executable(&file));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(is_executable(&file));
        assert!(!is_executable(dir.path()));
        assert!(!is_executable(&dir.path().join("missing")));
    }
}
