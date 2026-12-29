# Hex Editor

English · [简体中文](README.zh-CN.md)

Edit binary files in Winc, with an offset, hexadecimal and ASCII view.

## Requirements

Winc 0.4.0 or later. The plugin runs as the native program `.winc-bin/winc-hexeditor`
(`.winc-bin/winc-hexeditor.exe` on Windows) in the plugin folder. To build it, run
`cargo build --release` and copy `winc-hexeditor` from the cargo target directory into `.winc-bin`.
No font ships with the plugin; it uses the font Winc reports, or the platform monospace font.

## Using the editor

- Open a file with **Open With** → **Hex Editor**. Remote files work the same as local ones.
- Click the hex or ASCII column, or use the arrow keys, Page Up, Page Down, Home and End. In the
  hex column, Left and Right move between the two nibbles of a byte. Hold Shift to select.
- Type hex digits in the hex column (two nibbles per byte) or printable characters in the ASCII
  column. Insert inserts a `0x00` byte at the cursor; Delete removes the current byte or the
  selection; Backspace removes the previous byte. Ctrl/Cmd+Delete and Ctrl/Cmd+Backspace clear a
  nibble or a byte. Typing and paste overwrite bytes in place.
- Undo and redo cover up to 256 KiB of changes or 1024 batches.
- Copy, cut, paste and select all work from the edit menu. Copy gives hex text, or plain text when
  the ASCII column is active and every selected byte is printable. Cut removes the selected bytes.
  Paste accepts hex pairs in the hex column and plain text in the ASCII column.
- Saving writes the edits as one ranged patch, including insertions and deletions, or streams the
  whole file in 512 KiB chunks when the change set is too large for one request. If the file changed
  on disk while open, Winc rejects the write and the plugin reloads the file instead of overwriting
  it.
- The caret and cursor highlight appear once the canvas has keyboard focus (click once). The byte
  being edited is highlighted in both columns and underlined in the active column.

## Permissions

`file` scope `all`: the page opens any binary file the user chooses, including remote files, and
reads it in blocks. Writes only happen during a save, with the save token Winc gives the plugin.

## Limits

- A patch fits about 1 MiB of request body; larger change sets are streamed in whole-file chunks up
  to Winc's 16 MiB inline limit, and beyond that are refused rather than partially written.
- Paste is limited to 256 KiB, and copy to 256 KiB (32 KiB when the frame is inline). Deleting a
  selection larger than the block cache (about 4 MiB) is refused.
- The block cache holds 64 blocks of 64 KiB; larger files are read as you scroll.
- Character spacing can differ slightly when the platform monospace fallback is used.
