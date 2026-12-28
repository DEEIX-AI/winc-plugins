# Changelog

## 1.2.1

- List this plugin under `languages` in the Winc plugin catalog.

## 1.2.0

- Compile and Run File has the key binding `ctrl+alt+n` in Fortran documents.
- Requires Winc 0.3.539 or later.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Plugin toolbar buttons for fpm Build and fpm Test in Fortran files of fpm projects, next to
  Compile and Run File.

## 1.0.0

- First release.
- Compile and Run File with gfortran, for free-form and fixed-form sources.
- Compile Only with errors and warnings in the editor.
- fpm Build with diagnostics in the editor, and fpm Run and fpm Test.
