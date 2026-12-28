# Changelog

## 1.1.4

- List this plugin under `languages` in the Winc plugin catalog.

## 1.1.3

- Remove a wrong statement about language servers and formatters from the README.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Plugin toolbar button for Run Script in `.kts` files.

## 1.0.0

- First release.
- Run File: compile a single Kotlin file into a temporary jar and run it with `java -jar`.
- Run Script for `.kts` files with `kotlinc -script`.
