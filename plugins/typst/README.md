# Typst Live Preview

English · [简体中文](README.zh-CN.md)

Shows the typeset pages of a `.typ` file beside the source in Winc and follows every edit. Open a
file and choose **Split**. An untitled document set to Typst also works.

The manifest requires Winc `>=0.4.0`.

## Requirements

The plugin runs the native program `.winc-bin/winc-typst` (`winc-typst.exe` on Windows), which
contains Typst 0.15.1. The Typst CLI is not needed. The plugin makes no network requests.

It asks for access to all files so that it also works on a file outside a project folder. It reads
the document and the files it uses and looks for the main file as described below. It writes page
images to a temporary folder of Winc, and the files you export.

## Preview

- The page and the source scroll together, and you can jump from one to the other.
- Text can be selected, searched and copied, and links can be opened.
- Errors and warnings point to their place in the source. The last good pages stay visible while
  the source has an error.

### Continuous preview

**Pages or Continuous** in the toolbar switches all previews between the pages of the document and
one page without breaks. That page is as wide as the preview, so the text keeps its size and
wraps again when you resize the preview. The setting **Continuous preview** chooses the view a
preview starts with.

The continuous page leaves out headers, footers, page numbers and the columns of the page. Content
with a fixed width that is wider than the preview is cut off at the edge. The page numbers in an
outline are not those of the document. A very long document is shown in several parts.

### Dark pages

With the setting **Dark pages**, the preview shows the document in the background and text color of
Winc while Winc uses a dark theme. Light and dark are swapped and the hues stay. Photos and other
pixel images keep their colors, and so does a page that the document itself gives a dark fill.
Exported files do not change. This needs Winc 0.4.408 or later.

## Export

**Export Typst…** in the toolbar and in the menus of a `.typ` file writes the document as PDF, PNG,
SVG or HTML and opens the result. Unsaved text is included. A file of the same name is replaced,
unless the document itself uses it.

- **Pages…** limits the next export to pages such as `1-3, 5, 8-`. HTML has no pages.
- **Folder…** chooses the folder of the next export, and the setting **Export folder** the one it
  starts with. A relative path starts at the main file, and an empty one means beside it. A missing
  folder is created, except on an SSH host.
- **Pictures** switches the next PNG or SVG export between one file for each page, such as
  `report-1.png`, and one file with all pages below each other.

- PNG has 144 pixels per inch.
- HTML export is still experimental in Typst. It keeps the structure of the text and leaves out
  most of the layout, such as alignment, spacing and shapes.
- On an SSH host an exported file can have up to 16 MiB.

## Project files

Relative paths start at the file that contains them. Paths with a leading `/` start at the project
folder that is open in Winc, or at the folder of the document. Unsaved text of open files is used.

The preview also updates when an included file is saved in Winc or changes in the open folder.
Packages must already be in Typst's local package folders, because the plugin does not download
them.

### Parts of a document

A file that another one includes is shown within the whole document, at its own place. The plugin
looks for `#include` in the `.typ` files of its folder and of the two folders above, up to the
folder that is open in Winc, and follows them to the outermost file.

A comment in the first 20 lines names another main file, relative to the file that contains it:

```typst
// !TYPST main = ../main.typ
```

With its own name, a file is shown alone. On an SSH host only this comment is used.

## Fonts

The preview uses the fonts of the system and those included in Typst. Its page breaks match
`typst compile` with the same fonts. The setting **Font folders** adds folders with more fonts, one
on each line, for the preview and exports. A relative path starts at the open folder, and folders
inside are searched too. Restart Winc after installing or changing a font. For Chinese text, name a font in the document, for example on macOS:

```typst
#set text(font: ("Libertinus Serif", "Songti SC"), lang: "zh")
```

## Limits

- Four previews can be visible at the same time.
- A document can have 4,096 pages. Each file it uses can have up to 16 MiB, all together 128 MiB.

## Build

Run these commands in the root of the repository:

```sh
cargo build --release --locked -p winc-typst
mkdir -p plugins/typst/.winc-bin
cp target/release/winc-typst plugins/typst/.winc-bin/
```

On Windows, copy `winc-typst.exe` instead.
