# Hex Editor

English · [简体中文](README.zh-CN.md)

Edit binary files in place in Winc, with an offset, hexadecimal and ASCII view.

The plugin declares one file page (`openWithOnly`, so it appears in **Open With** without becoming
the default viewer). Use **Open With** → **Hex Editor** on a file to edit it. Remote files work the
same way as local ones.

## Requirements

The manifest requires Winc `>=0.4.0` (plugin protocol revision 48: canvas `edit`, `winc/readFile`
`range` and `tab`, `winc/writeFile` `edits`, `appearance`).

The plugin runs as the native program `.winc-bin/winc-hexeditor` (`.winc-bin/winc-hexeditor.exe` on
Windows) in the plugin folder. To build it, run `cargo build --release` and copy `winc-hexeditor`
from the cargo target directory into `.winc-bin`. No font ships with the plugin: it uses the font
reported by Winc's `appearance.font.family`, or the platform's monospace font as a fallback.

## Using the editor

- **Focus.** The caret and the single-byte cursor highlight appear only after the canvas has keyboard
  focus. Winc grants focus on the first press and reports it through `winc/focused`; click once to
  start typing. The byte being edited is highlighted in both the hex and ASCII columns and
  underlined in the column being edited.
- **Navigation.** Click anywhere in the hex or ASCII column, or use the arrow keys, Page Up,
  Page Down, Home and End. In the hex column, Left and Right move between the high and low nibble of
  a byte. Hold Shift to extend the selection.
- **Editing.** Type hex digits in the hex column (two nibbles per byte) or printable characters in
  the ASCII column. Backspace and Delete clear a nibble or a byte; edits overwrite in place and do
  not insert or remove bytes. Undo and redo cover up to 256 KiB of changes or 1024 batches.
- **Clipboard.** Copy, cut, paste and select all use Winc's edit commands. Copy takes the selection
  as hex text, or as plain text when the ASCII column is active and every selected byte is printable.
  Paste accepts hex byte pairs in the hex column and plain text in the ASCII column.
- **Saving.** Saving goes through Winc's normal save flow. The plugin sends the edits as a single
  ranged `winc/writeFile` patch; when the change set is too large for one patch request, it streams
  the whole file in 512 KiB chunks instead. A clean save still confirms the flow with an empty
  patch. If the file changed on disk while open, Winc rejects the write; the plugin then drops the
  stale edits, reloads the length and tells the user.

## Permissions

- `file` with `scope: all` — the page opens arbitrary binary files anywhere on disk and on remote
  hosts, and reads them in blocks throughout the session. A narrower scope cannot express "any file
  the user opens with this editor", which is the whole point of a file page chosen per file in Open
  With. Writes are confined to the save flow: `winc/writeFile` is only accepted with the `saveToken`
  of an ongoing `winc/save`, and Winc refuses it when the file changed on disk since it was opened.

## Known limits

- The editor overwrites bytes in place; it cannot insert, delete or resize a file.
- Ranged patches are capped at roughly 1 MiB of request body, and streamed whole-file writes stay
  within Winc's 16 MiB inline file limit. Change sets beyond that are refused rather than partially
  written.
- A single paste is limited to 256 KiB, and a copy to 256 KiB (32 KiB when carried inline in the
  frame reply).
- Only the visible blocks are cached (64 KiB × 64 blocks); very large files are read in blocks as
  you scroll.
- Font metrics come from the font Winc reports. If no usable font is found, the platform monospace
  fallback is used and character spacing can differ slightly from the editor.

## Layout

- `plugin.json` — manifest: page, permissions, per-platform binaries.
- `src/main.rs` — entry point and locale tables.
- `src/model.rs` — document model: edits, nibble cursor and selection, batched undo and redo,
  block cache, paste parsing, save-run merging.
- `src/font.rs` — resolves `appearance.font.family` as a font file path or a family name in the
  system font directories, falling back to Menlo, Consolas or DejaVu Sans Mono.
- `src/render.rs` — RGBA frame painting: offset, hex and ASCII columns, selection, cursor and theme
  colours, laid out with the editor's font size, line height and colours.
- `src/protocol.rs` — Winc session: page lifecycle, `winc/canvasFrame` events (keys, edits,
  pointer, wheel), clipboard, `winc/readFile` range reads with version probing, and the
  `winc/save` → `winc/writeFile` save flow.
- `locales/` — user-facing strings in English and Simplified Chinese.
