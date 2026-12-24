# Data Files

English · [简体中文](README.zh-CN.md)

Browse, search and convert JSON, YAML, TOML, XML, INI, properties and `.env` files in Winc. Once
approved, the preview of such a file shows its values as a tree or in columns and follows every
edit. A section below the file tree outlines the file in the editor.

The manifest requires Winc `>=0.4.0`.

## Requirements

The plugin runs the native program `.winc-bin/winc-data-files` (`winc-data-files.exe` on
Windows) on the computer running Winc. Nothing else needs to be installed. The plugin makes no
network requests.

It asks for access to all files so that it also works on a file outside a project folder. It
reads the document you preview or outline and writes only the files made with the save menu.

## Reading a document

- **Tree** shows all values. Click a row to select it and to open or close it. **Collapse All**
  beside the view selector closes everything again.
- **Columns** shows one level per column, up to two at a time. The path below leads back to the
  levels before them.
- The panel at the bottom describes the selected value, with its path, type and content. **Show in
  Source** in the toolbar moves the editor to it.

JSON may contain comments, trailing commas and the other additions of JSON5. In `.jsonl` and
`.ndjson` files each line is a value. YAML aliases and merge keys are resolved, and several
documents in a file become a list. While the source has an error, the page names the place and
keeps showing the last values.

In XML, an attribute is a key that starts with `@`, `#text` is the text beside attributes or other
elements, and elements with the same name become a list. A property list (`.plist`) shows the
values it stands for. INI covers `.ini`, `.cfg`, `.conf`, `.editorconfig`, `.gitconfig` and
`.npmrc` files among others, and a key that a section repeats has a list of its values. All values
in XML, INI, properties and `.env` files are texts.

The values of a `.env` file are hidden, since they often hold passwords and keys. Click one to see
it.

Some texts are explained further: times and dates, Unix timestamps, URLs, colors, `data:` images,
JSON inside a text and the content of a JWT, whose signature is not checked.

**Related Values** compares a field across all items of a list and counts each value, including
the items where the field is missing. **Schema** shows a JSON Schema that fits the value.

## Outline

**Data Outline** below the file tree lists all keys of the data file in the editor with their
types and marks the one at the caret. Click a name to go to it, and an arrow to open or close it.
Winc shows the section collapsed at first.

## Searching

The search field finds keys and values. Text that starts with `$.` or `$[` is a JSONPath, for example
`$..name` or `$.users[?@.age > 30]`. Up and Down move through the results, Enter shows the
selected one in its context and Escape clears the search. With an empty search field, Up and Down
move through the values and Enter opens or closes one. In columns, Enter goes one level in and
Escape one level back.

## Converting

The save menu at the end of the toolbar writes the selected object or array or all search results
as JSON, YAML, TOML or CSV into a new file beside the source and opens it. It never replaces a file. The page says why a value does not
fit a format, such as `null` in TOML.

Winc itself formats and minifies JSON with the commands **Pretty-Print JSON** and
**Minify JSON**.

## Limits

- A list or an object shows its first 100 children, more on request and up to 300 at a time.
- Values nested more than 200 levels deep and YAML aliases that repeat over 1,000,000 values are
  refused.
- Comments are not kept when converting.
