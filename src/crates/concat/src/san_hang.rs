// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Săn hàng win, the person's own product finder, inside the launch screen.
//!
//! Săn hàng win is a local web app of theirs, kept in `~/Documents` under
//! one of the names in `FOLDERS`, that finds products selling well on
//! Facebook, TikTok, Douyin and 1688. Its Make video builds a PAO project
//! around a video it found and hands it to the window (`open_documents`).
//! The launch screen shows its page in the projects' panel
//! (`san_hang_view`), and this is the server behind that page: found
//! running, or started the way its own launcher, `Mở Săn Hàng.command`,
//! starts it - `node src/may-chu.js` in its folder, logging to
//! `du-lieu/may-chu.log` - with no terminal and no browser. The server is
//! left running when PAO quits, as the launcher leaves it.
//!
//! A machine without the app has no Săn hàng win in the sidebar.

use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where Săn hàng win may live, under the home folder, first found wins:
/// the folder it was first made in, then the names of its public
/// repositories (github.com/doytastyle-del/san-hang-win, san-hang-pao)
/// as `git clone` leaves them in Documents.
const FOLDERS: [&str; 3] = [
    "Documents/tự tìm sản phẩm",
    "Documents/san-hang-win",
    "Documents/san-hang-pao",
];
/// Its server, in that folder.
const SERVER: &str = "src/may-chu.js";
/// Where its server listens (the launcher's `DIA_CHI`).
const ADDRESS: ([u8; 4], u16) = ([127, 0, 0, 1], 3200);
/// The page the panel opens on: the videos, where Make video is.
pub const PAGE: &str = "http://127.0.0.1:3200/#video";
/// How long a server started here has to answer, as the launcher allows.
const START_TIME: Duration = Duration::from_secs(20);

/// Săn hàng win's folder, when this machine has it. Only on a Mac, where
/// the page can be shown.
pub fn folder() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let home = std::env::var_os("HOME")?;
    FOLDERS
        .iter()
        .map(|f| Path::new(&home).join(f))
        .find(|folder| folder.join(SERVER).is_file())
}

/// Whether the server answers.
fn answers() -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(ADDRESS), Duration::from_millis(300)).is_ok()
}

/// Node, where the launcher looks for it: its PATH puts `~/.local/bin`,
/// Homebrew and `/usr/local/bin` first, and a window started from the Dock
/// has none of them on its own.
fn node() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut places: Vec<PathBuf> = Vec::new();
    if let Some(home) = &home {
        places.push(home.join(".local/bin"));
    }
    places.push("/opt/homebrew/bin".into());
    places.push("/usr/local/bin".into());
    if let Some(path) = std::env::var_os("PATH") {
        places.extend(std::env::split_paths(&path));
    }
    places
        .into_iter()
        .map(|place| place.join("node"))
        .find(|node| node.is_file())
}

/// Makes sure the server is running, on a thread of its own, and hands
/// `done` the outcome: at once when it already answers, once it does when
/// it had to be started, or the reason it could not be.
pub fn ensure_server(done: impl FnOnce(Result<(), String>) + Send + 'static) {
    let ran = std::thread::Builder::new()
        .name("san hang".into())
        .spawn(move || done(start_server()));
    if let Err(error) = ran {
        log::warn!("san hang: could not start a thread for its server: {error}");
    }
}

fn start_server() -> Result<(), String> {
    if answers() {
        return Ok(());
    }
    let folder = folder().ok_or("Săn hàng win is not on this machine")?;
    let node = node().ok_or("no Node.js found")?;
    let logs = folder.join("du-lieu");
    std::fs::create_dir_all(&logs).map_err(|error| error.to_string())?;
    // Its page is written by its scanners' report step; a first run has to
    // write it before the server has anything to serve, as the launcher does.
    if !folder.join("ket-qua/danh-sach-bai-win.html").is_file() {
        log::info!("san hang: writing its page for the first time");
        for step in [
            "chay.js",
            "chay-tiktok.js",
            "chay-douyin.js",
            "chay-1688.js",
        ] {
            let _ = Command::new(&node)
                .arg(format!("src/{step}"))
                .arg("--chi-bao-cao")
                .current_dir(&folder)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("may-chu.log"))
        .map_err(|error| error.to_string())?;
    let errors = log.try_clone().map_err(|error| error.to_string())?;
    let mut command = Command::new(&node);
    command
        .arg(SERVER)
        .current_dir(&folder)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(errors);
    // Its own group, as the launcher's `nohup ... &` gives it: nothing
    // aimed at PAO's reaches it, and it outlives PAO.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut server = command.spawn().map_err(|error| error.to_string())?;
    log::info!(
        "san hang: started its server (pid {}) with {}",
        server.id(),
        node.display()
    );
    let began = Instant::now();
    while began.elapsed() < START_TIME {
        if answers() {
            // Reaped when it ends, so an exit while PAO runs leaves no
            // zombie behind.
            let _ = std::thread::Builder::new()
                .name("san hang server".into())
                .spawn(move || server.wait());
            return Ok(());
        }
        if let Ok(Some(status)) = server.try_wait() {
            return Err(format!("its server ended with {status}"));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(format!(
        "its server did not answer within {} s",
        START_TIME.as_secs()
    ))
}
