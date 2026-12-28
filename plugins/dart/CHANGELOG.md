# Changelog

## 1.2.1

- List this plugin under `languages`, `formatters` in the Winc plugin catalog.

## 1.2.0

- Use the language server of the Dart SDK for completion, navigation, problems and Format Document.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Plugin toolbar buttons for Run Tests in Dart packages and for Flutter: Run in Flutter apps, next
  to Run File.

## 1.0.0

- First release.
- Run File with `dart run`.
- Run Tests, Analyze with diagnostics in the editor, Format Project and Get Packages for Dart
  packages.
- Run, Run Tests, Build with a remembered target platform and Get Packages for Flutter apps.
