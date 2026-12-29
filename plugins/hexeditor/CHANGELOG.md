# Changelog

## 0.2.0

- Insert and delete bytes: Insert inserts a `0x00` byte at the cursor, Delete removes the current
  byte or the selection, and Backspace removes the previous byte.
- Files can grow and shrink; saves send variable-length patches, and large change sets stream the
  whole file at its new length.
- Ctrl/Cmd+Delete and Ctrl/Cmd+Backspace clear a nibble or a byte; Cut removes the selected bytes.
- Undo and redo cover inserts and deletes, and keep working across saves.
- Refresh the cached blocks after saving so the view shows the written bytes.

## 0.1.0

- First release.
- Open binary files in an offset, hexadecimal and ASCII view drawn on a canvas with the editor's font
  and theme colours.
- Edit single hex nibbles or ASCII bytes, with undo, redo, copy, cut, paste and select all.
- Load only the visible blocks through ranged reads and save back as one patch, or as a chunked
  whole-file write when the change set is too large for a single patch.
- Detect changes made on disk while the file is open and reload instead of overwriting them.
- English and Simplified Chinese interface text.
