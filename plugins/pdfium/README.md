# Better PDF

English · [简体中文](README.zh-CN.md)

Read, search and annotate PDFs in Winc. Once approved, the plugin opens `*.pdf`
files by default. Use **Open With** to switch to Winc PDF Preview.

The manifest requires Winc `>=0.4.0`.

## Requirements

The plugin runs the native program `.winc-bin/winc-pdfium` (`winc-pdfium.exe` on Windows)
on the computer running Winc, including for SSH projects. It loads the PDFium library
from the same folder. The plugin does not download software or fonts.

| Platform | PDFium library in `.winc-bin` | Chinese fonts in order of preference |
| -------- | ----------------------------- | ------------------------------------ |
| macOS | `libpdfium.dylib` | PingFang SC, Hiragino Sans GB, Songti SC |
| Windows | `pdfium.dll` | Microsoft YaHei, SimSun, DengXian |
| Linux | `libpdfium.so`. On Debian or Ubuntu, run `sudo apt install fonts-noto-cjk` for the font. | Noto Sans CJK SC, Source Han Sans SC, WenQuanYi Micro Hei |

Restart the plugin after installing a font.

## Reading and editing

Winc requests tiles at display resolution. Page sizes come from the PDF, including
A4 and Letter. Select, copy and find text using the PDF's text layer. Click a link
to jump to a page or open a web or email address. Winc handles the link.

Use the highlight, underline and strikeout tools to mark the text of the page. Drag over the
text, and the mark follows its lines. Other PDF programs show these marks as well.
These tools need Winc 0.4.408 or later.

Use the pen, highlighter, line, arrow, rectangle, ellipse or text tool. The eraser
removes a whole annotation. Undo and Redo follow the annotation history.

For a mixed Chinese and English text box, the plugin chooses the first listed
embeddable font that covers the whole box. It keeps both scripts on one baseline
and wraps opening and closing punctuation with the adjacent text. A box grows to
the height of its text. ASCII boxes use Helvetica.

**Save** and **Save As** write ink, stamp and text markup annotations to a temporary PDF.
The plugin embeds a subset of the selected font, so the saved stamp can be
read on a computer without that font. Editing the text again requires a suitable
local font. Winc replaces the destination and confirms the save. **Revert**
reloads the file to discard changes. A failed save or revert preserves your edits.

## Limits and checks

- Only recognised plugin annotations are editable. Other annotations stay in the
  PDF. PDFium rewrites changed files. Keep the original for archival use.
- Signed, encrypted and damaged PDFs that open are read-only. A page that cannot be
  read is blank. Form fields show their values but cannot be edited. No OCR,
  password prompt, JavaScript or launch actions.
- Find searches page text. Text boxes are separate annotations. Reading order,
  vertical columns and mixed writing directions depend on the PDF's character
  mapping and layout. Characters missing from all supported fonts are rejected.
- Limits per file are 256 MiB, 4,096 pages, 4 MiB of annotations and 128 history
  entries within 8 MiB. A page can contain 256 KiB of text and 65,536 clusters. Each text box allows 10,000 characters and 128 lines.

Run `.winc-bin/winc-pdfium --selftest` with a listed font installed. Append a PDF path
to time its first page. Use `.winc-bin\winc-pdfium.exe` on Windows. Editing checks use
disposable copies. The check was run on macOS with PDFium 159.
