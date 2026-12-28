# Changelog

## 1.2.1

- List this plugin under `languages`, `debuggers`, `snippets` in the Winc plugin catalog.

## 1.2.0

- Provide the Go language server.
- Provide the Go debugger.
- Requires Winc 0.4.0 or later.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Test Function at Cursor runs the nearest Test, Benchmark, Example or Fuzz function.
- Run Package with Arguments, Run Tests Matching Pattern, Format All Files and Generate.
- Vet messages printed with a `vet:` prefix are now recognized.
- Toolbar buttons for Test Current Package and Go Vet, and more entries in the file, tab, editor and
  folder menus.
- 40 snippets.

## 1.0.0

- First release.
- Run File, Run Package, Run Tests and Test Current Package.
- Build and Vet with diagnostics in the editor, and Mod Tidy.
