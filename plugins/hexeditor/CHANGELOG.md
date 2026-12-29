# Changelog

## 0.1.0

- First release.
- Open binary files in an offset, hexadecimal and ASCII view drawn on a canvas with the editor's font
  and theme colours.
- Edit single hex nibbles or ASCII bytes, with undo, redo, copy, cut, paste and select all.
- Load only the visible blocks through ranged reads and save back as one patch, or as a chunked
  whole-file write when the change set is too large for a single patch.
- Detect changes made on disk while the file is open and reload instead of overwriting them.
- English and Simplified Chinese interface text.
