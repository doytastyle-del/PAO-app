// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah

//! Where the app keeps what belongs to this machine rather than to a
//! project: the recents list, remembered settings, downloaded models.
//!
//! Two directories, named by the app identifier and following each
//! platform's convention for configuration and data. On macOS they are the
//! same folder. On an iPhone the settings are in the sandbox's
//! `Application Support` and the rest in its `Caches`. On Windows the
//! settings roam (`%APPDATA%`) and the models and caches stay on the
//! machine (`%LOCALAPPDATA%`), since gigabytes of model have no business
//! following a domain profile to every PC it logs into. On Linux they
//! follow the XDG split.
//!
//! Or one directory, chosen by the person running the app: a folder named
//! `portable` beside the executable holds both, and nothing is written
//! anywhere else on the machine. That is what makes the zip a portable
//! build - unpack it on a stick, make the folder, and the settings, recents
//! and models travel with it and leave with it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The app identifier, which is also the folder name everywhere.
///
/// A desktop's is PAO's own, the bundle identifier PAO.app carries, so PAO
/// keeps its settings, recents, models and logs apart from an upstream
/// Concat.app on the same machine. A phone's is still Concat's: Android
/// and iOS ship PAO under the app id `app.concat.editor`, and the phone
/// apps' own code finds the folder by that name - the Android shell hands
/// the engine `files/app.concat.editor`, and shares the log from its
/// `logs`. A new name there would part the log from the data, and copy
/// every model byte by byte while the app opens.
pub const IDENTIFIER: &str = if cfg!(any(target_os = "android", target_os = "ios")) {
    "app.concat.editor"
} else {
    "app.pao.editor"
};

/// The folders a desktop's builds before PAO's own identifier used, newest
/// first: Concat's `app.concat.editor`, and `org.standalones.concat`, which
/// some of Concat's builds moved it to, leaving a link at the other name.
/// [`adopt`] copies the first that is a folder - through a link - into
/// PAO's, once, and leaves it for Concat.app. A phone's identifier never
/// changed, so a phone has none, and copies nothing.
const FORMER_IDENTIFIERS: &[&str] = if cfg!(any(target_os = "android", target_os = "ios")) {
    &[]
} else {
    &["app.concat.editor", "org.standalones.concat"]
};

/// The app's own directories on this machine.
#[derive(Clone, Debug)]
pub struct AppDirs {
    /// Small state: recents, remembered settings, the template library.
    pub config: PathBuf,
    /// Large state: downloaded models.
    pub data: PathBuf,
}

impl AppDirs {
    /// The platform's directories for this app, created lazily by whoever
    /// writes into them - or the `portable` folder beside the executable,
    /// when there is one. On the first run under PAO's own identifier, the
    /// folders of the builds before it are copied in first; see `adopt`.
    pub fn locate() -> Result<AppDirs, String> {
        if let Some(portable) = portable_root() {
            return Ok(AppDirs::under(&portable));
        }
        let os = std::env::consts::OS;
        let dirs = conventional(os, &|name| std::env::var_os(name))?;
        tell(adopt(&dirs.config));
        // A Mac's two are one folder, copied in by now or not to be.
        if dirs.data != dirs.config {
            tell(adopt(&dirs.data));
        }
        if convention(os) == Convention::Windows {
            move_data(&dirs.config, &dirs.data);
        }
        Ok(dirs)
    }

    /// Both directories under one root. For tests, and for anyone running
    /// a portable build out of a folder.
    pub fn under(root: &Path) -> AppDirs {
        AppDirs {
            config: root.to_path_buf(),
            data: root.to_path_buf(),
        }
    }

    /// The effect packages and looks the user imported, each in a folder
    /// of its own. Read by the window, and by every process that draws
    /// the edit apart from it: an export's worker, an agent's server.
    pub fn effects(&self) -> PathBuf {
        self.config.join("effects")
    }

    /// Where what the user made and cannot download again is kept - the
    /// Audio page's own sounds, the voices they cloned: `data` everywhere
    /// but an iPhone, whose `data` is `Caches`, which the phone may empty
    /// when it runs short of space and does not back up. There it is
    /// `config`, `Application Support`, which it keeps.
    pub fn library(&self) -> PathBuf {
        if cfg!(target_os = "ios") {
            self.config.clone()
        } else {
            self.data.clone()
        }
    }
}

/// The folders under `data`, each named where it is made: models, caches
/// and logs. What is not listed is the settings', and stays in `config`.
const DATA_FOLDERS: [&str; 10] = [
    "cutout-models",  // concat-vision, models.rs
    "whisper-models", // concat-speech, transcribe.rs
    "tts-models",     // concat-speech, tts.rs
    "cards",          // concat, studio.rs
    "titles",         // titles.rs
    "updates",        // updates.rs
    "logs",           // logs.rs
    "audio",          // sounds.rs: the Audio page's own sounds; see `library`
    "voices",         // voices.rs: saved cloned voices; see `library`
    "sounds",         // sounds.rs: Concat's sounds, downloaded on first use
];

/// Moves what an older build kept under `from` - Windows kept models and
/// settings in one roaming folder - into `to`, once: a folder already at
/// `to` is left alone. A rename, so nothing is copied when both are on one
/// volume, as %APPDATA% and %LOCALAPPDATA% are; a folder that will not move
/// stays behind, and is downloaded or rebuilt again where it is now looked
/// for.
fn move_data(from: &Path, to: &Path) {
    if from == to {
        return;
    }
    for name in DATA_FOLDERS {
        let (old, new) = (from.join(name), to.join(name));
        if old.is_dir() && !new.exists() {
            let _ = std::fs::create_dir_all(to);
            let _ = std::fs::rename(&old, &new);
        }
    }
}

/// Copies the folder a former identifier named, beside `folder`, into
/// `folder`, once: the settings, recents, models and the user's own sounds
/// and voices of the builds before PAO's own identifier, so the first run
/// under it does not open on an empty app and fetch every model again.
/// Nothing happens when `folder` exists already or there is nothing to
/// copy.
///
/// A copy, not a move: the old folder stays for an upstream Concat.app on
/// the same machine, which shares it no longer, and a project that took a
/// sound from the Audio page or a saved voice still finds it at the path
/// it holds. On a Mac the copy is a clone (`cp -c`), which takes no room
/// until either side changes, so hundreds of megabytes of models cost
/// nothing; elsewhere, or where cloning fails, the files are copied. It is
/// made beside `folder` under a working name and renamed into place only
/// once whole, so a copy cut short is never taken for the app's folder: it
/// is cleared and made again on the next run. A copy that fails leaves the
/// app starting afresh in `folder`, as a first run does. What Concat keeps
/// there about its own runs, rather than the person's, stays out of it;
/// see [`leave_out_runs`].
///
/// Every process that starts locates the folders - the window, an agent's
/// server, the command line - and on a first run several can at once. So
/// the copy is made holding a lock on `<identifier>.copying.lock` beside
/// `folder` ([`std::fs::File::lock`]: `flock` on a Mac and on Linux,
/// `LockFileEx` on Windows): one process copies, and the others wait for
/// it and find its copy in place. The lock is the operating system's, let
/// go with its process however that ends, so a working copy the holder
/// finds was cut short by a process that died, and is no one's to finish.
/// The lock's file goes once the folder is in place.
///
/// Returns what happened, for the log: nothing when there was nothing to
/// do, or another process did it.
fn adopt(folder: &Path) -> Vec<Note> {
    let mut notes = Vec::new();
    let (Some(parent), Some(name)) = (folder.parent(), folder.file_name()) else {
        return notes;
    };
    if name != IDENTIFIER || folder.exists() {
        return notes;
    }
    let Some(former) = FORMER_IDENTIFIERS
        .iter()
        .filter_map(|former| std::fs::canonicalize(parent.join(former)).ok())
        .find(|former| former.is_dir())
    else {
        return notes;
    };
    let lock = parent.join(format!("{IDENTIFIER}.copying.lock"));
    let held = hold(&lock);
    // Another process may have put its copy in place while this one waited.
    if !folder.exists() {
        if let Err(error) = &held {
            // A file system without locks: the copy is still made, as it
            // was before there was a lock, rather than not at all.
            notes.push((
                log::Level::Warn,
                format!(
                    "start: could not lock {}: {error}; {} is copied in without it",
                    lock.display(),
                    former.display()
                ),
            ));
        }
        let working = parent.join(format!("{IDENTIFIER}.copying"));
        notes.push(copy_in(&former, folder, &working));
    }
    // A process that opens the file from here on finds the folder first,
    // and has no need of it.
    if folder.exists() {
        let _ = std::fs::remove_file(&lock);
    }
    drop(held);
    notes
}

/// The lock at `path`, made if it is not there, and held until the file is
/// dropped: waits for whoever holds it now.
fn hold(path: &Path) -> std::io::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

/// Copies `former` into `folder` by way of `working`, beside it: made whole
/// there, cleared of Concat's runs, and only then renamed into place. Made
/// holding the lock, so a `working` already there was left by a process
/// that died, and is cleared first. Says how it went.
fn copy_in(former: &Path, folder: &Path, working: &Path) -> Note {
    let _ = std::fs::remove_dir_all(working);
    let started = std::time::Instant::now();
    if let Err(error) = copy_tree(former, working).and_then(|()| leave_out_runs(working)) {
        let _ = std::fs::remove_dir_all(working);
        return (
            log::Level::Warn,
            format!(
                "start: could not copy {} into {}: {error}; PAO starts afresh there",
                former.display(),
                folder.display()
            ),
        );
    }
    match std::fs::rename(working, folder) {
        Ok(()) => (
            log::Level::Info,
            format!(
                "start: copied {} into {} in {}",
                former.display(),
                folder.display(),
                concat_log::span(started.elapsed())
            ),
        ),
        Err(error) => {
            let _ = std::fs::remove_dir_all(working);
            if folder.exists() {
                // Made meanwhile by a process that did not wait for the
                // lock - a build from before it. It is the app's folder
                // now, and nothing of it is put over.
                (
                    log::Level::Warn,
                    format!(
                        "start: {} was made while {} was being copied into it; PAO keeps it as it is",
                        folder.display(),
                        former.display()
                    ),
                )
            } else {
                (
                    log::Level::Warn,
                    format!(
                        "start: could not put the copy of {} in place at {}: {error}; PAO starts afresh there",
                        former.display(),
                        folder.display()
                    ),
                )
            }
        }
    }
}

/// Takes out of a copy what Concat keeps in its folder about its own runs
/// rather than the person's settings. The listing its window's server is
/// found by, `automation.json`, and `automation.json.<pid>`, the file it
/// is written through (concat-server's discovery.rs): copied, it sends
/// PAO's MCP server to Concat's window, token and all. Safe start's mark,
/// `startup/running` (the window's `safe_start`, through jobs.rs'
/// `Tripwire`): left by a Concat starting, or by one whose start failed,
/// it would read as PAO's own last start having failed, and PAO would draw
/// in software. And `logs` (logs.rs), whose newest is the run of a Concat
/// open now, unfinished, which PAO's first run would report as its own run
/// that crashed. Each name is spelled out here, as its writer has it: the
/// server is above this crate, and the window above both.
fn leave_out_runs(copy: &Path) -> std::io::Result<()> {
    let gone = |removed: std::io::Result<()>| match removed {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    for entry in std::fs::read_dir(copy)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == "automation.json" || name.starts_with("automation.json.") {
            gone(std::fs::remove_file(entry.path()))?;
        }
    }
    gone(std::fs::remove_file(copy.join("startup").join("running")))?;
    gone(std::fs::remove_dir_all(copy.join("logs")))
}

/// What copying a former folder in did, at the level it is worth.
type Note = (log::Level, String);

/// What [`adopt`] did this run, kept for the log: the window opens its log
/// only once it has located its folders, the log being in them, so a line
/// said as the copy was made reached no file. See [`take_adoption_notes`].
static NOTES: Mutex<Vec<Note>> = Mutex::new(Vec::new());

/// Says what [`adopt`] did - in the log, for a process that has one open
/// already, as an agent's server has - and keeps it for a process that
/// opens its log after.
fn tell(notes: Vec<Note>) {
    for (level, text) in notes {
        log::log!(level, "{text}");
        if let Ok(mut kept) = NOTES.lock() {
            kept.push((level, text));
        }
    }
}

/// What copying a former identifier's folder in did this run, each line
/// with the level it is worth: for a process that opens its log after
/// locating its folders, as the window does, to write then. Taken once;
/// empty when nothing was copied or tried.
pub fn take_adoption_notes() -> Vec<(log::Level, String)> {
    NOTES
        .lock()
        .map(|mut kept| std::mem::take(&mut *kept))
        .unwrap_or_default()
}

/// `from`, a folder, copied whole to `to`, which does not exist yet: by
/// cloning on a Mac where the volume can, else file by file; see
/// [`copy_files`] for what becomes of a link.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if cfg!(target_os = "macos") {
        let cloned = std::process::Command::new("/bin/cp")
            .arg("-cR")
            .arg(from)
            .arg(to)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if cloned.is_ok_and(|status| status.success()) {
            return Ok(());
        }
        let _ = std::fs::remove_dir_all(to);
    }
    copy_files(from, to)
}

/// `from`'s files copied to `to` one by one, its folders made as they come.
/// A link is made again as a link on a Mac and on Linux, as `cp -R` makes
/// it, so it reaches what it reached before. Windows makes a symbolic link
/// only with a right few accounts have, so there what a link or a junction
/// reaches is copied in its place; see [`copy_reached`].
fn copy_files(from: &Path, to: &Path) -> std::io::Result<()> {
    let top = std::fs::canonicalize(from)?;
    copy_folder(from, to, &mut vec![top])
}

/// [`copy_files`] from one folder down, `copying` holding the real path of
/// every folder from the top down to `from`.
fn copy_folder(from: &Path, to: &Path, copying: &mut Vec<PathBuf>) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            copy_link(&source, &target, copying)?;
        } else if kind.is_dir() {
            let real = copying
                .last()
                .map_or_else(|| source.clone(), |parent| parent.join(entry.file_name()));
            copying.push(real);
            let copied = copy_folder(&source, &target, copying);
            copying.pop();
            copied?;
        } else {
            std::fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

/// The link at `source` made again at `target`; see [`copy_files`].
#[cfg(unix)]
fn copy_link(source: &Path, target: &Path, _: &mut Vec<PathBuf>) -> std::io::Result<()> {
    std::os::unix::fs::symlink(std::fs::read_link(source)?, target)
}

/// What the link at `source` reaches, copied to `target`; see
/// [`copy_reached`].
#[cfg(not(unix))]
fn copy_link(source: &Path, target: &Path, copying: &mut Vec<PathBuf>) -> std::io::Result<()> {
    copy_reached(source, target, copying)
}

/// What the link at `source` reaches, copied to `target` in its place: a
/// folder's files, or a file's bytes. A link that reaches nothing this
/// account can read has nothing to copy, and is left out; so is one that
/// reaches a folder being copied (`copying`) or a folder above one, which
/// would copy that folder into itself, again at every level, until the
/// disk filled or Windows refused the path - and the whole copy with it.
#[cfg_attr(unix, allow(dead_code))]
fn copy_reached(source: &Path, target: &Path, copying: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let Ok(reached) = std::fs::canonicalize(source) else {
        return Ok(());
    };
    if !reached.is_dir() {
        return std::fs::copy(&reached, target).map(drop);
    }
    if copying.iter().any(|folder| folder.starts_with(&reached)) {
        return Ok(());
    }
    copying.push(reached);
    let copied = copy_folder(source, target, copying);
    copying.pop();
    copied
}

/// Which platform's rule names the directories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Convention {
    /// `~/Library/Application Support`, both directories in one.
    Apple,
    /// `%APPDATA%` for the settings, `%LOCALAPPDATA%` for the rest.
    Windows,
    /// The XDG bases, or their defaults under the home directory.
    Xdg,
}

/// The convention for `os`, as `std::env::consts::OS` names it.
///
/// An iPhone is Apple's, as a Mac is: its `HOME` is the app's sandbox,
/// where `Library` is the app's own and the top of the container is not a
/// place the app may make folders. It used to fall through to the XDG branch, and the
/// settings, the recents and the log went to `~/.config` and
/// `~/.local/share`. https://github.com/jub0t/Concat/issues/299
fn convention(os: &str) -> Convention {
    match os {
        "macos" | "ios" => Convention::Apple,
        "windows" => Convention::Windows,
        _ => Convention::Xdg,
    }
}

/// Apple's directories under `home`. A Mac keeps both in one folder in
/// `Application Support`. An iPhone keeps the settings there and the rest -
/// models, caches, logs, every one of them made again or downloaded again
/// when missing - in `Caches`, which the phone does not back up to iCloud
/// and may empty when it runs short of space.
fn apple(home: &Path, phone: bool) -> AppDirs {
    let library = home.join("Library");
    let config = library.join("Application Support").join(IDENTIFIER);
    let data = if phone {
        library.join("Caches").join(IDENTIFIER)
    } else {
        config.clone()
    };
    AppDirs { config, data }
}

/// The `portable` folder beside the executable, when someone has made one.
/// A folder rather than a marker file, because it *is* where everything
/// then goes, and its presence is the whole of the switch: no flag, no
/// setting, nothing to remember. A phone's executable has no such
/// neighbour, and the desktop's never has one unless a person put it there.
fn portable_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let folder = exe.parent()?.join("portable");
    folder.is_dir().then_some(folder)
}

/// The directories `os`'s convention names, under the folders the
/// environment names for it, read through `var`: where [`AppDirs::locate`]
/// looks, before anything is copied in.
fn conventional(os: &str, var: &dyn Fn(&str) -> Option<OsString>) -> Result<AppDirs, String> {
    let home = || {
        var("HOME")
            .or_else(|| var("USERPROFILE"))
            .map(PathBuf::from)
            .ok_or_else(|| "could not locate the home directory".to_owned())
    };
    match convention(os) {
        Convention::Apple => Ok(apple(&home()?, os == "ios")),
        Convention::Windows => {
            let config = var("APPDATA")
                .map(PathBuf::from)
                .ok_or_else(|| "APPDATA is not set".to_owned())?
                .join(IDENTIFIER);
            let data = var("LOCALAPPDATA")
                .map(PathBuf::from)
                .map_or_else(|| config.clone(), |base| base.join(IDENTIFIER));
            Ok(AppDirs { config, data })
        }
        // Linux follows the XDG split. Android arrives here too: the
        // activity names both bases before the window starts, since an
        // app process there has no home directory to derive them from.
        Convention::Xdg => {
            let base = |variable: &str| {
                var(variable)
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
            };
            let config_base = match base("XDG_CONFIG_HOME") {
                Some(path) => path,
                None => home()?.join(".config"),
            };
            let data_base = match base("XDG_DATA_HOME") {
                Some(path) => path,
                None => home()?.join(".local").join("share"),
            };
            Ok(AppDirs {
                config: config_base.join(IDENTIFIER),
                data: data_base.join(IDENTIFIER),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a link reaches, copied in its place as Windows copies it: a
    /// folder's files and a file's bytes come in; a link to the folder
    /// being copied, or to one above it, and a link that reaches nothing,
    /// are left out rather than copying the folder into itself or failing
    /// the copy.
    #[cfg(unix)]
    #[test]
    fn a_link_copied_as_what_it_reaches_never_copies_a_folder_into_itself() {
        use std::os::unix::fs::symlink;
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let root = scratch.path();
        let former = root.join("app.concat.editor");
        let outside = root.join("elsewhere");
        std::fs::create_dir_all(former.join("voices")).expect("a folder");
        std::fs::create_dir_all(&outside).expect("a folder");
        std::fs::write(former.join("settings.json"), b"{}").expect("a file");
        std::fs::write(outside.join("model.bin"), b"model").expect("a file");
        symlink(&former, former.join("self")).expect("a link");
        symlink(root, former.join("up")).expect("a link");
        symlink(&former, former.join("voices").join("back")).expect("a link");
        symlink(&outside, former.join("ext")).expect("a link");
        symlink(outside.join("model.bin"), former.join("one.bin")).expect("a link");
        symlink(root.join("gone"), former.join("gone")).expect("a link");

        let copy = root.join("copy");
        std::fs::create_dir_all(&copy).expect("a folder");
        let top = std::fs::canonicalize(&former).expect("a real path");
        let voices = top.join("voices");
        for name in ["self", "up", "ext", "one.bin", "gone"] {
            copy_reached(&former.join(name), &copy.join(name), &mut vec![top.clone()])
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        copy_reached(
            &former.join("voices").join("back"),
            &copy.join("back"),
            &mut vec![top.clone(), voices],
        )
        .expect("left out");

        assert!(!copy.join("self").exists(), "not the folder into itself");
        assert!(!copy.join("up").exists(), "not a folder above it");
        assert!(!copy.join("back").exists(), "not from below either");
        assert!(!copy.join("gone").exists(), "nothing to copy");
        assert_eq!(
            std::fs::read(copy.join("ext").join("model.bin")).expect("copied"),
            b"model",
            "a folder elsewhere comes in"
        );
        assert_eq!(
            std::fs::read(copy.join("one.bin")).expect("copied"),
            b"model",
            "a file's bytes come in"
        );
        assert!(
            !copy.join("one.bin").is_symlink(),
            "as a file of its own, not a link"
        );
    }

    /// Every platform's convention names both directories by the
    /// identifier, under the folders its environment names. Read from an
    /// environment of the test's own, never this machine's: `locate` would
    /// look in the real home, and on a machine Concat has run on, copy
    /// Concat's folder in there.
    #[test]
    fn the_directories_are_named_by_the_identifier() {
        let base = std::env::temp_dir().join("concat-dirs-environment");
        let everything = |name: &str| Some(base.join(name).into_os_string());
        for os in ["macos", "ios", "windows", "linux", "android"] {
            let dirs = conventional(os, &everything).expect("locates");
            for dir in [&dirs.config, &dirs.data] {
                assert!(dir.ends_with(IDENTIFIER), "{os}: {}", dir.display());
                assert!(dir.starts_with(&base), "{os}: {}", dir.display());
                assert!(dir.is_absolute(), "{os}: {}", dir.display());
            }
        }
        // Windows: the settings roam, and the models stay on the machine.
        let windows = conventional("windows", &everything).expect("locates");
        assert_eq!(windows.config, base.join("APPDATA").join(IDENTIFIER));
        assert_eq!(windows.data, base.join("LOCALAPPDATA").join(IDENTIFIER));
        // Linux with no XDG bases set: their defaults, under the home.
        let home = base.join("HOME");
        let home_alone = |name: &str| (name == "HOME").then(|| home.clone().into_os_string());
        let linux = conventional("linux", &home_alone).expect("locates");
        assert_eq!(linux.config, home.join(".config").join(IDENTIFIER));
        assert_eq!(
            linux.data,
            home.join(".local").join("share").join(IDENTIFIER)
        );
    }

    /// A Mac and an iPhone keep their directories where Apple says to;
    /// Android and Linux take the XDG bases.
    #[test]
    fn an_iphone_follows_apples_convention() {
        assert_eq!(convention("ios"), Convention::Apple);
        assert_eq!(convention("macos"), Convention::Apple);
        assert_eq!(convention("windows"), Convention::Windows);
        assert_eq!(convention("android"), Convention::Xdg);
        assert_eq!(convention("linux"), Convention::Xdg);
    }

    #[test]
    fn a_mac_keeps_one_folder_and_an_iphone_caches_the_rest() {
        let home = Path::new("/home");
        let mac = apple(home, false);
        let support = home
            .join("Library")
            .join("Application Support")
            .join(IDENTIFIER);
        assert_eq!((&mac.config, &mac.data), (&support, &support));
        let phone = apple(home, true);
        assert_eq!(phone.config, support);
        assert_eq!(
            phone.data,
            home.join("Library").join("Caches").join(IDENTIFIER)
        );
    }

    /// The folder of a former identifier - reached through the link some
    /// of Concat's builds left at the other name - is copied into PAO's,
    /// whole, once; the old one stays as it was, for Concat.app and for
    /// paths projects hold; and a folder already there is left be. With no
    /// former folder, nothing at all is made.
    #[test]
    #[cfg_attr(
        any(target_os = "android", target_os = "ios"),
        ignore = "a phone has no former folder to copy in"
    )]
    fn the_former_identifiers_folder_is_copied_in() {
        let root = std::env::temp_dir().join(format!("concat-adopt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let folder = root.join(IDENTIFIER);
        assert!(adopt(&folder).is_empty());
        assert_eq!(
            std::fs::read_dir(&root).unwrap().count(),
            0,
            "nothing to copy, and nothing made: no folder, no lock"
        );

        let real = root.join("org.standalones.concat");
        std::fs::create_dir_all(real.join("voices")).unwrap();
        std::fs::create_dir_all(real.join("whisper-models")).unwrap();
        std::fs::write(real.join("settings.json"), b"{}").unwrap();
        std::fs::write(real.join("voices").join("me.wav"), b"voice").unwrap();
        std::fs::write(real.join("whisper-models").join("ggml.bin"), b"model").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, root.join("app.concat.editor")).unwrap();

        let notes = adopt(&folder);
        assert!(
            matches!(notes.as_slice(), [(log::Level::Info, copied)] if copied.contains("copied")),
            "{notes:?}"
        );
        assert!(
            folder.is_dir() && !folder.is_symlink(),
            "a folder of its own"
        );
        assert_eq!(std::fs::read(folder.join("settings.json")).unwrap(), b"{}");
        assert_eq!(
            std::fs::read(folder.join("voices").join("me.wav")).unwrap(),
            b"voice"
        );
        assert_eq!(
            std::fs::read(folder.join("whisper-models").join("ggml.bin")).unwrap(),
            b"model"
        );
        assert!(
            !root.join(format!("{IDENTIFIER}.copying")).exists(),
            "no working copy left"
        );
        assert!(
            !root.join(format!("{IDENTIFIER}.copying.lock")).exists(),
            "no lock left"
        );
        // The old folder is untouched.
        assert_eq!(
            std::fs::read(real.join("voices").join("me.wav")).unwrap(),
            b"voice"
        );

        // Run again: what PAO changed in its own folder is kept.
        std::fs::write(folder.join("settings.json"), b"{\"dark\":true}").unwrap();
        assert!(adopt(&folder).is_empty());
        assert_eq!(
            std::fs::read(folder.join("settings.json")).unwrap(),
            b"{\"dark\":true}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A copy cut short - its working folder left behind - is cleared and
    /// made again, never taken for the app's folder.
    #[test]
    #[cfg_attr(
        any(target_os = "android", target_os = "ios"),
        ignore = "a phone has no former folder to copy in"
    )]
    fn a_copy_cut_short_is_made_again() {
        let root = std::env::temp_dir().join(format!("concat-adopt-short-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let former = root.join("app.concat.editor");
        std::fs::create_dir_all(&former).unwrap();
        std::fs::write(former.join("recents.json"), b"[]").unwrap();
        let working = root.join(format!("{IDENTIFIER}.copying"));
        std::fs::create_dir_all(&working).unwrap();
        std::fs::write(working.join("half"), b"").unwrap();

        let folder = root.join(IDENTIFIER);
        adopt(&folder);
        assert!(folder.join("recents.json").is_file());
        assert!(
            !folder.join("half").exists(),
            "the cut-short copy was not used"
        );
        assert!(!working.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Every process that starts locates the folders, and on a first run
    /// several can at once: the window and an agent's server, say. One
    /// copies, and the others wait for it and find its copy in place: one
    /// whole copy, with nothing lost and nothing copied into it twice.
    #[test]
    #[cfg_attr(
        any(target_os = "android", target_os = "ios"),
        ignore = "a phone has no former folder to copy in"
    )]
    fn processes_starting_together_make_one_whole_copy() {
        const STARTING: usize = 8;
        let root = tempfile::tempdir().expect("scratch");
        let former = root.path().join("app.concat.editor");
        for shelf in 0..4 {
            let models = former.join("whisper-models").join(format!("shelf-{shelf}"));
            std::fs::create_dir_all(&models).unwrap();
            for model in 0..50 {
                let bytes = format!("model {shelf}.{model}");
                std::fs::write(models.join(format!("{model}.bin")), bytes).unwrap();
            }
        }
        std::fs::write(former.join("settings.json"), b"{}").unwrap();

        let folder = root.path().join(IDENTIFIER);
        let together = std::sync::Barrier::new(STARTING);
        let notes: Vec<Note> = std::thread::scope(|scope| {
            let starts: Vec<_> = (0..STARTING)
                .map(|_| {
                    scope.spawn(|| {
                        together.wait();
                        adopt(&folder)
                    })
                })
                .collect();
            starts
                .into_iter()
                .flat_map(|start| start.join().expect("a start"))
                .collect()
        });
        assert_eq!(files_in(&folder), files_in(&former), "one whole copy");
        assert!(
            matches!(notes.as_slice(), [(log::Level::Info, copied)] if copied.contains("copied")),
            "copied once, and nothing went wrong: {notes:?}"
        );
        assert!(!root.path().join(format!("{IDENTIFIER}.copying")).exists());
        assert!(
            !root
                .path()
                .join(format!("{IDENTIFIER}.copying.lock"))
                .exists()
        );
    }

    /// Every file under `folder`, by its path inside it, with what it holds.
    fn files_in(folder: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut files = std::collections::BTreeMap::new();
        let mut folders = vec![folder.to_path_buf()];
        while let Some(at) = folders.pop() {
            for entry in std::fs::read_dir(&at).expect("a folder") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let inside = path.strip_prefix(folder).expect("inside").to_path_buf();
                    files.insert(inside, std::fs::read(&path).expect("readable"));
                }
            }
        }
        files
    }

    /// What Concat keeps in its folder about its own runs stays out of the
    /// copy: the listing its window's server is found by and the file that
    /// is written through, safe start's mark, and the logs. Everything else
    /// comes in, and Concat's folder keeps all of it.
    #[test]
    #[cfg_attr(
        any(target_os = "android", target_os = "ios"),
        ignore = "a phone has no former folder to copy in"
    )]
    fn what_concat_keeps_about_its_runs_is_left_out() {
        let root = tempfile::tempdir().expect("scratch");
        let former = root.path().join("app.concat.editor");
        std::fs::create_dir_all(former.join("startup")).unwrap();
        std::fs::create_dir_all(former.join("logs")).unwrap();
        std::fs::write(former.join("settings.json"), b"{}").unwrap();
        std::fs::write(former.join("automation.json"), b"{\"pid\": 4242}").unwrap();
        std::fs::write(former.join("automation.json.4242"), b"{\"pid\"").unwrap();
        std::fs::write(former.join("startup").join("running"), b"4242").unwrap();
        let run = former.join("logs").join("concat-20261129-080000.log");
        std::fs::write(run, b"Concat log").unwrap();

        let folder = root.path().join(IDENTIFIER);
        adopt(&folder);
        assert_eq!(std::fs::read(folder.join("settings.json")).unwrap(), b"{}");
        for kept in [
            "automation.json",
            "automation.json.4242",
            "startup/running",
            "logs",
        ] {
            assert!(!folder.join(kept).exists(), "{kept} was copied in");
            assert!(
                former.join(kept).exists(),
                "{kept} went from Concat's folder"
            );
        }
    }

    /// A folder that appears while the copy is being made - by a process
    /// that did not wait for the lock, a build from before it - is the
    /// app's: it is kept as it is, and the copy is cleared rather than put
    /// over it.
    #[test]
    fn a_folder_made_while_copying_is_kept() {
        let root = tempfile::tempdir().expect("scratch");
        let former = root.path().join("former");
        std::fs::create_dir_all(&former).unwrap();
        std::fs::write(former.join("settings.json"), b"{}").unwrap();
        let folder = root.path().join(IDENTIFIER);
        let ours = folder.join("logs").join("pao-20261129-080000.log");
        std::fs::create_dir_all(folder.join("logs")).unwrap();
        std::fs::write(&ours, b"PAO log").unwrap();
        let working = root.path().join(format!("{IDENTIFIER}.copying"));

        let (level, note) = copy_in(&former, &folder, &working);
        assert_eq!(level, log::Level::Warn, "{note}");
        assert!(note.contains("keeps it as it is"), "{note}");
        assert_eq!(std::fs::read(&ours).unwrap(), b"PAO log");
        assert!(
            !folder.join("settings.json").exists(),
            "nothing put over it"
        );
        assert!(!working.exists(), "the copy is cleared");
    }

    /// An older layout's models move to the new home once, and the settings
    /// beside them stay where they were.
    #[test]
    fn the_models_move_and_the_settings_stay() {
        let root = std::env::temp_dir().join(format!("concat-dirs-{}", std::process::id()));
        let (roaming, local) = (root.join("roaming"), root.join("local"));
        std::fs::create_dir_all(roaming.join("whisper-models")).unwrap();
        std::fs::write(roaming.join("whisper-models").join("base.bin"), b"model").unwrap();
        std::fs::write(roaming.join("settings.json"), b"{}").unwrap();

        move_data(&roaming, &local);
        assert!(local.join("whisper-models").join("base.bin").is_file());
        assert!(!roaming.join("whisper-models").exists());
        assert!(roaming.join("settings.json").is_file());
        assert!(!local.join("settings.json").exists());

        // A second run finds them moved and changes nothing.
        move_data(&roaming, &local);
        assert!(local.join("whisper-models").join("base.bin").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }
}
