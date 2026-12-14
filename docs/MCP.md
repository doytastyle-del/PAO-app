# PAO for AI agents (MCP)

PAO ships an [MCP](https://modelcontextprotocol.io) server inside the app. An agent - Claude Code, Claude Desktop, or any other MCP client - starts it as `PAO --mcp` and can then create projects, import media, cut, add titles and captions, keyframe, apply effects, look at frames and export, with the same edit commands the window uses. Nothing extra to install.

PAO is built on Concat, the open-source video editor, and its MCP server comes from Concat; that is why some names below start with `concat`: the `concat_version` tool, effect ids such as `concat.warm`, the project files `concat.json` and `concat.lock`, and the `CONCAT_*` variables.

## Set it up

Point your client at PAO's binary, `/Applications/PAO.app/Contents/MacOS/PAO`, with the one argument `--mcp`.

**Claude Code:**

```sh
claude mcp add pao -- /Applications/PAO.app/Contents/MacOS/PAO --mcp
```

**Claude Desktop** (Settings > Developer > Edit Config, `claude_desktop_config.json`), and most other clients, which take the same shape:

```json
{
  "mcpServers": {
    "pao": {
      "command": "/Applications/PAO.app/Contents/MacOS/PAO",
      "args": ["--mcp"]
    }
  }
}
```

## How it reaches PAO

`PAO --mcp` works one of two ways, and the `concat_version` tool says which (`mcp.mode`):

- **Through the window** (`window`). When PAO is open with **Settings > Automation > Scripts and apps** on, the window writes where its server is, and its token, to `automation.json` in PAO's config folder (readable only by you). The MCP server finds it and goes through the window's server. This is the safer way while you are editing: the agent cannot open the project you have on screen and save over it, and exports take turns with yours.
- **On its own** (`headless`). Otherwise the MCP server runs PAO's engine itself, with no window. Nothing has to be open. Every PAO process locks the project folders it has open (`concat.lock`, let go on close or when the process dies), so a project open in the window is refused here with a note to turn on Automation and use `--mcp window`, and the window refuses a project an agent has open.

Choose explicitly with `--mcp window` (fail rather than run on its own) or `--mcp headless`; the default is `--mcp auto`. To reach a server elsewhere, set `CONCAT_API_ADDRESS` (e.g. `127.0.0.1:7420`) and `CONCAT_API_TOKEN` in the client's `env` for the server.

Either way the agent writes files - projects, exports, frames - only under your home folder. Set `CONCAT_MCP_ROOTS` (a `:`-separated path list) to allow other folders in headless mode.

The agent edits projects of its own. To have it edit the project open in the window while you watch, turn on **Let scripts edit the project that's open** under the server's switch in Settings > Automation, and run the agent with `--mcp window` (or `auto`, with the server on). This is "live mode":

- Every call naming that project runs in the window, whether or not the agent called `project_open` first, and after a `project_close` as before it: `project_open` only returns it as the window has it, unsaved edits included, and nothing is opened twice. Reads see what is on screen, and each edit lands on the timeline as it is made, one step in your undo history (a batch is one step), and marks the project unsaved like your own.
- The window saves it by itself a moment after each edit, as it does yours. `project_save` saves it as Save (⌘S) does and answers once it is written. `project_close` does not close it and lets nothing go: with `save: true` it saves as `project_save` does, and otherwise does nothing; the window keeps the project open, and later calls naming it still run in the window. To stop scripts editing it, turn the switch off.
- `edit_undo` and `edit_redo` take back only the newest edits made through the same server: every agent and script connected to it shares them. Once you, or a caller of another server (the Claude assistant has one of its own), have edited since, the undo is refused rather than undoing that work; you can undo anything with ⌘Z.
- An edit that arrives while you are dragging waits for the drag to end. A call the window cannot get to within ten seconds is refused as `busy`, with nothing changed, so the agent can send it again. Turning the server off or changing its address drops whatever was still on its way, unapplied.
- A server runs its calls one at a time, so a call waiting on the window holds up the other callers of the same server: up to ten seconds while the window has not got to it, and up to seventy once it has started.
- Frames and exports of that project are rendered from a copy of it, off the window's thread, and exports take turns with yours.

## What the agent can do

Tools are named for what they do, and their argument schemas are generated from the PAO API's own types, so they carry the same limits and descriptions the engine does.

| Area | Tools |
| --- | --- |
| Projects | `project_list`, `project_create`, `project_open`, `project_save`, `project_close`, `project_set_video` |
| Reading | `timeline_read` (compact: lanes, clips in time order, media, ids; a caption lane of more than 30 captions is summed up on its lane - their span, the first and last few with their ids - and `lane` reads its clips a page at a time, each page going on `after` the last clip the one before listed, so an edit between pages skips nothing; a page also names `nextId`, the first clip it left out, and the next page begins there should that clip now come first or the last one listed be gone, so a ripple that takes the last clip listed away and pulls the rest back before it skips nothing either), `project_get` (everything), `concat_version` |
| Media | `media_probe`, `media_import` |
| Editing | `clip_add`, `clips_add_sequence`, `clip_trim`, `clips_split`, `clips_move`, `clips_move_to_new_lane`, `clips_remove`, `clip_update`, `clip_transform`, `clip_speed`, `clip_frame`, `track_add`, `timeline_linkage` |
| Picture | `clip_masks`, `mask_key_set`, `clip_stabilize`, `clip_reframe` (a wide take filling a tall frame and following the person in it), `timeline_background` |
| Sound | `clip_cut_silences` (the pauses in a voice cut out and closed up), `clip_auto_duck` (music lowered while someone speaks, under the volume ride the clip already has; its keys are written anew), `sounds_list` (the sound effects and music PAO carries, then the Music library's instrumental tracks by mood, all CC0), `sound_add` (one of them laid at a time on the first lane with room, copied into the project - a track downloaded first, once - one undo step) |
| Titles and captions | `title_add`, `shapes_list` (the Stickers cards and the style each places), `title_style_words` (some words in another colour, weight, size...), `title_clear_word_styles`, `captions_add` (captions written out whole, on a caption lane of their own, in the look, place, word effect and sales-word switch of the window's Captions sheet unless told otherwise; restyle them all with `edit_apply` and `setCaptionLook`), `captions_transcribe` (what is said in a clip, each word with its time, heard with the window's speech model - in Vietnamese in a Vietnamese window - and waited for as `export_wait` waits; a long transcript comes in pages), `captions_cancel` (stops a hearing), `captions_place` (a hearing's words as captions over their clip, taken by its job with only the misheard stretches corrected: in short runs, whole lines or one word at a time, with a karaoke, highlight, box or reveal word effect keyed to each word, and with `keywords` its sales words and prices picked out in a colour of their own) |
| Voices | `titles_read_aloud` (titles or captions read aloud where they stand, each sped up to fit, up to 1.3 times), `voiceover_add` (a script read aloud at a time); both read only in a Vietnamese voice unless given a `model` (refused, with what to download, when none is installed), say in `reads` which model read, and wait for the reading with progress; one still reading when the wait is up is followed with `export_wait` and stopped with `export_cancel` |
| Keyframes and effects | `keyframe_set`, `keyframe_clear`, `clip_animate` (how a clip comes on, goes off and loops), `effects_list`, `effect_layer_add`, `effect_key_set` |
| Anything else | `edit_apply` (any edit command, or a batch of them as one undo step), `edit_undo`, `edit_redo` |
| Templates | `template_list`, `template_instantiate` |
| Export | `export_start`, `export_status`, `export_wait` (with progress), `export_cancel` |
| Looking | `preview_frame` (the composited frame as an image), `project_cover` (the project's cover as a PNG), `clips_bounds` (where each title and shape is drawn) |

Edits stay in memory until `project_save`, except on the project open in the window in live mode, which the window saves as it goes. Times are seconds; a keyframe's position is a fraction of its clip (0 to 1); sizes and offsets are fractions of the frame.

## Protocol

MCP over stdio, newline-delimited JSON-RPC 2.0. Both protocol eras are served: the `initialize` handshake (2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05) and the per-request `_meta` of 2026-07-28 with `server/discover`. `ping`, `tools/list`, `tools/call`, progress notifications for `export_wait`, `captions_transcribe`, `titles_read_aloud` and `voiceover_add`, and `notifications/cancelled` are supported. Standard output carries only protocol; the server logs to standard error.

For scripts that do not speak MCP, the same API is served as JSON-RPC lines on a socket from Settings > Automation; `PAO --schema` prints its whole contract as JSON Schema.

## Handing a project to the window (macOS)

A script or another app that made a project with `--mcp headless` can show it to the person with `open -a PAO <project folder>`, once it has called `project_close` (or its server has exited) so the folder is no longer locked. The window opens it as File › Open does, whether PAO was running or not: a project already on screen is saved and closed first. Media files handed over the same way (`open -a PAO clip.mp4`, or Finder's Open With) go where dropping them on the window puts them: on the launch screen they start a new project, and otherwise they go into the open project's bin.
