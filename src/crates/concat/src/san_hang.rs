// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Săn hàng win, the person's own product finder, one press from the
//! launch screen.
//!
//! Săn hàng win is a local web app of theirs, kept in
//! `~/Documents/tự tìm sản phẩm`, that finds products selling well on
//! Facebook, TikTok, Douyin and 1688. Its Make video builds a PAO project
//! around a video it found and hands it to the window (`open_documents`);
//! this is the way back. It is opened by its own launcher,
//! `Mở Săn Hàng.command`, run with no terminal: the launcher starts its
//! server when it is not running and opens its page in the browser, so
//! what it does stays the app's own business. Its server is left running
//! when PAO quits, as the launcher leaves it.
//!
//! A machine without the launcher has no button.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where Săn hàng win lives, under the home folder.
const FOLDER: &str = "Documents/tự tìm sản phẩm";
/// Its launcher, in that folder.
const LAUNCHER: &str = "Mở Săn Hàng.command";

/// The launcher, when this machine has it. Only on a Mac: it is a zsh
/// script that ends by opening the page with `open`.
pub fn launcher() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let home = std::env::var_os("HOME")?;
    let path = Path::new(&home).join(FOLDER).join(LAUNCHER);
    path.is_file().then_some(path)
}

/// Runs the launcher on a thread of its own and, when it fails, hands
/// `failed` the reason. It waits for the server for up to twenty seconds
/// when it has to start one, so the window never waits on it.
pub fn open(failed: impl FnOnce(String) + Send + 'static) {
    let Some(launcher) = launcher() else {
        failed(format!(
            "{} not found",
            Path::new(FOLDER).join(LAUNCHER).display()
        ));
        return;
    };
    log::info!("san hang: opening Săn hàng win");
    let ran = std::thread::Builder::new()
        .name("san hang".into())
        .spawn(move || {
            let mut command = Command::new("/bin/zsh");
            command
                .arg(&launcher)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if let Some(folder) = launcher.parent() {
                command.current_dir(folder);
            }
            // The server it starts is its own: a group of its own, so
            // nothing aimed at PAO's reaches it.
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                command.process_group(0);
            }
            match command.status() {
                Ok(status) if status.success() => {
                    log::info!("san hang: Săn hàng win is open in the browser");
                }
                Ok(status) => {
                    log::warn!("san hang: its launcher ended with {status}; the page did not open");
                    failed(status.to_string());
                }
                Err(error) => {
                    log::warn!("san hang: could not run its launcher: {error}");
                    failed(error.to_string());
                }
            }
        });
    if let Err(error) = ran {
        log::warn!("san hang: could not start a thread to open it: {error}");
    }
}
