// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Embeds the templates and the sounds that ship with the app into the
//! binary.
//!
//! Each template is a folder under `templates/` named after its id, holding
//! the `template.json` a saved template has and the `poster.jpg` its
//! gallery card shows. This script lists the folders and writes a table of
//! `include_str!`s and `include_bytes!`s, so adding a built-in template is
//! adding a folder: nothing in Rust names it.
//!
//! The sounds are the files in `sounds/` beside their `manifest.json`, the
//! Audio page's built-in shelf (see `sounds.rs`), written as a table of
//! `include_bytes!`s the same way; a phone carries none.

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let templates = root.join("templates");
    println!("cargo:rerun-if-changed={}", templates.display());

    let mut ids: Vec<String> = std::fs::read_dir(&templates)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.path().join("template.json").is_file())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    ids.sort();

    let mut table = String::from(
        "/// Every built-in template: its folder name, which is its id, its \
         document, and its poster if it has one.\n\
         pub(super) static BUILTIN: &[(&str, &str, Option<&[u8]>)] = &[\n",
    );
    for id in &ids {
        let dir = templates.join(id);
        let manifest = dir.join("template.json");
        println!("cargo:rerun-if-changed={}", manifest.display());
        // Only files that exist are watched: cargo counts a missing one as
        // changed on every build. One added later is still seen, through
        // the watch on `templates/` above.
        let poster = dir.join("poster.jpg");
        let poster = if poster.is_file() {
            println!("cargo:rerun-if-changed={}", poster.display());
            format!("Some(include_bytes!({:?}))", poster.display().to_string())
        } else {
            "None".to_owned()
        };
        writeln!(
            table,
            "    ({id:?}, include_str!({:?}), {poster}),",
            manifest.display().to_string()
        )
        .expect("write");
    }
    table.push_str("];\n");

    let out =
        PathBuf::from(std::env::var("OUT_DIR").expect("out dir")).join("builtin_templates.rs");
    std::fs::write(out, table).expect("write builtin_templates.rs");

    sounds(&root);
}

/// The built-in sounds' table: the manifest, and every file beside it but
/// the manifest and the folder's README, by name. Empty on a phone, whose
/// app stays small, and while there is no `sounds/manifest.json`.
fn sounds(root: &std::path::Path) {
    let folder = root.join("sounds");
    println!("cargo:rerun-if-changed={}", folder.display());
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let manifest = folder.join("manifest.json");
    let carried = manifest.is_file() && os != "android" && os != "ios";
    let mut files: Vec<String> = if carried {
        std::fs::read_dir(&folder)
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok())
                    .filter(|entry| entry.path().is_file())
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| {
                        name != "manifest.json" && name != "README.md" && !name.starts_with('.')
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    files.sort();

    let mut table =
        String::from("/// The built-in shelf's manifest, empty when the app carries none.\n");
    if carried {
        println!("cargo:rerun-if-changed={}", manifest.display());
        writeln!(
            table,
            "pub(super) static MANIFEST: &[u8] = include_bytes!({:?});",
            manifest.display().to_string()
        )
        .expect("write");
    } else {
        table.push_str("pub(super) static MANIFEST: &[u8] = b\"\";\n");
    }
    table.push_str(
        "/// Every file the manifest may name, by its name.\n\
         pub(super) static FILES: &[(&str, &[u8])] = &[\n",
    );
    for name in &files {
        let file = folder.join(name);
        println!("cargo:rerun-if-changed={}", file.display());
        writeln!(
            table,
            "    ({name:?}, include_bytes!({:?})),",
            file.display().to_string()
        )
        .expect("write");
    }
    table.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("out dir")).join("builtin_sounds.rs");
    std::fs::write(out, table).expect("write builtin_sounds.rs");
}
