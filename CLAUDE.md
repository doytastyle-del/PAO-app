# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Concat is a local-first video editor (a CapCut alternative): a Rust engine with a GPU compositor, a Slint UI, and the same edit API exposed over JSON-RPC, gRPC and MCP.

## This checkout is PAO, a fork

Branch `vi-capcut` builds **PAO**, a personal fork of Concat (upstream `origin` = `jub0t/Concat`). What differs, and must stay so:

- **Name and icon.** Everything a user, a log reader or an agent reads says PAO: UI text in every locale, engine messages, the MCP server's name, title, instructions and tool texts, the assistant's prompt and its MCP server key (`pao`, tools `mcp__pao__*`), log prose and log file names (`pao-*.log`), the power assertion, export working files, and the data folder `app.pao.editor` on desktops (`concat_host::dirs::IDENTIFIER`, the bundle identifier; the first run copies a former `app.concat.editor`/`org.standalones.concat` folder in by cloning, under a lock, without Concat's live state, and leaves it for Concat.app; phones keep `app.concat.editor`, the name their own app code reads). Stored or contractual identifiers stay Concat's on purpose: crates and Rust names, the `concat` cargo binary (bundled as PAO), `concat.json`, `concat.opened.json`, `concat.lock`, the `"concat"` key in project, template and `automation.json` files and in the version reply, effect ids `concat.*`, the `concat_version` tool, and the `CONCAT_*` env vars. Renaming those would break existing projects, the cross-process lock, or API clients.
- **No requests to Concat's servers.** `concat_host::updates::CHECKS` and `concat_host::sounds::ONLINE` are `false`; `models::sources_for` never lists Concat's mirror; the launch screen links nowhere outside the app. After any upstream merge, grep for `jub0t`, `concatapp`, `concat.standalones.org` and `api.github.com` and keep new code from reaching them.
- **Attribution.** PAO stays AGPL-3.0-or-later and keeps Concat's SPDX headers and copyright notices; Settings › Version names Concat.
- **Additions:** Vietnamese locale and system-language startup, live mode (upstream PR #601 plus hardening), and the Claude assistant pane (`concat-assistant` crate, `panes/assistant*`), which drives the user's own Claude Code CLI on their subscription.
- **Upstream is behind on purpose.** Upstream replaced its project model with `concat-doc` after our last merge; porting live mode and the assistant onto it is a separate job.
- `scripts/bundle-pao-macos.sh --install` builds `dist/PAO.app` and copies it to `/Applications`.

## The Cargo workspace is `src/`, not the repo root

Every `cargo` command runs from `src/`; running from the repo root is the most common way a build fails. The Python scripts (`scripts/locales.py`, `scripts/models.py`) run from the repo root.

## Build prerequisites

Rust is pinned to 1.93.1 by `src/rust-toolchain.toml`. You also need FFmpeg 7+ development libraries, cmake and a C++ compiler (whisper.cpp is built from source). On macOS: `brew install ffmpeg`, and if pkg-config does not find it, `export FFMPEG_DIR=$(brew --prefix ffmpeg)` (what CI does). Never commit machine paths to `src/.cargo/config.toml`.

## Commands (from `src/`)

```sh
cargo dev                               # alias: run the window with the `quick` profile (optimised, incremental) — use this to try changes
cargo run -p concat                     # the window, debug
cargo build --profile app -p concat     # shipping binary (fat LTO, panic=abort, stripped) — never use it for tests

# What CI checks
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace           # CI uses nextest (one process per test); `cargo test` also works
cargo test --workspace --doc
cargo clippy -p concat-server -p concat-cli --features grpc --all-targets -- -D warnings

# Single crate / single test
cargo test -p concat-project <test_name_substring>
cargo nextest run -p concat-host --test export every_edit_still_exports

# GPU-backed tests (real wgpu pipeline; the only thing that catches WGSL bind-group/pipeline errors)
cargo test -p concat-effects -p concat-export -p concat-render -p concat-project --features gpu

# After touching any .slint file or its Rust wiring: the Slint macro regenerates bindings,
# so mismatches only surface in a check of the app crate itself
cargo check -p concat

# Exercise the engine without the window
cargo run -p concat-cli -- probe in.mp4
cargo run -p concat-cli -- render in.mp4 out.mp4 --frames 120
cargo run -p concat-cli -- api '{"method":"catalogue.list","kind":"filter"}'
cargo run -p concat-cli -- serve        # JSON-RPC on 127.0.0.1:7420, token-authenticated
```

From the repo root: `python3 scripts/locales.py --check` (when UI strings change) and `python3 scripts/models.py --check` (when downloadable models change). CI runs both.

## Architecture

`src/README.md` holds the crate table and is the map to read first; every crate's `src/lib.rs` opens with a `//!` block describing its job. The dependency arrows only point one way:

```
concat (Slint window) -> concat-speech -> concat-host -> {concat-export, concat-project, concat-media} -> concat-core
                                                     -> concat-render -> concat-core
                                                        concat-export -> concat-effects -> concat-project
concat-cli / concat-mcp -> concat-server / concat-api -> concat-host
```

- `concat-core` has zero dependencies (std only). Only `concat-media` knows FFmpeg exists. If `core` seems to need `media`, the code belongs in another crate.
- **One edit path.** Every edit is a serialisable `concat_project::commands::Command`, applied through the host's `Session` and the undo stack (`concat_project::editor::Editor`). The window, `concat-api`'s `edit.apply`, JSON-RPC/gRPC (`concat-server`) and MCP (`concat-mcp`) all send the same commands and get the same refusals. `concat-api` is the single dispatcher; the transports only carry it.
- **MCP schemas are generated, not written.** `concat-mcp` tool input schemas come from `schemars` on the API and project types (the `schema` features). A field added to a command reaches agents with no MCP code change. The app binary serves MCP as `concat --mcp` (window or headless backend; see `docs/MCP.md`).
- **Effects are data packages.** Each effect, filter, transition and audio effect is a folder `src/crates/concat-effects/packages/concat.<name>/` (`effect.toml`, `effect.wgsl` or an FFmpeg chain template, `fixtures.toml`), auto-discovered by `build.rs`. No Rust registration is needed; if a new package doesn't show up, `cargo clean -p concat-effects`. `concat-cli check` validates a package.
- Titles are rasterised by `concat-text` into frame-sized canvases, so a title's transform means the same as footage's. Background removal (ONNX Runtime and Segment Anything brushes) lives in `concat-vision`. Transcription (whisper.cpp) and TTS (Kokoro via sherpa-onnx, Chatterbox via ONNX Runtime) live in `concat-speech`, all compiled in. Nothing is spawned at runtime.
- Desktop, iOS and Android share one window library; `src/crates/concat/src/platform.rs` is where they differ. The UI is ~74 `.slint` files under `src/crates/concat/ui/`. `concat-mobile` is a UniFFI spike for a native Android shell; the phone build scripts are in `src/scripts/`.

## Conventions that aren't obvious

- **Time.** The engine uses exact `concat_core::time::Rational`, never `f64`. The saved document (`concat-project`, `concat.json`) deliberately uses f64 seconds and String ids. The document format is frozen by existing user projects: old projects must always load, and format changes go through `DOCUMENT_VERSION`.
- Graphs use arena handles, not pointers (`concat_core::arena`). Use threads, not async, on the render path. Keep generics shallow until three call sites need them. The engine avoids cleverness on purpose.
- Log through the `log` facade (`log::info!`, etc.), never stdout/stderr. Logs go to `<app data>/logs/`; `CONCAT_LOG=debug` raises the level.
- Every UI string goes through `I18n.t("key")` with dotted lowerCamelCase keys. Add the English to `src/crates/concat/locales/en.json`, then run `scripts/locales.py`. Text preset names are not localised. Effect, filter and transition words (names, descriptions, shelves, knob labels, choices) stay English in their manifests; PAO shows them in Vietnamese from `src/crates/concat/locales/effects/vi.json` via `effect_names.rs`, whose test fails when a package or a knob has no Vietnamese, so a new package needs its words added there.
- New downloadable models go in `models/manifest.toml` as well as their engine table.
- Every new source file starts with:
  ```rust
  // SPDX-License-Identifier: AGPL-3.0-or-later
  // SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors
  ```
- Commits are signed off (`git commit -s`) under the CLA (`CLA.md`).
- Build profiles: dependencies are built at opt-level 2 even in dev, because decoding is unusable unoptimised. Incremental builds are off for dev/test and on for `quick`.

## Repo-local context

- `.claude/skills/run-concat/` covers building, launching and verifying the GUI (there is no headless UI automation). `.claude/skills/study-editors/` covers benchmarking against CapCut and DaVinci Resolve under a strict clean-room rule: never copy, convert or load their assets.
- `audit/` holds dated, code-verified audits of the whole tree (window, engine, host/API/security). Read them for known issues before deep changes.
