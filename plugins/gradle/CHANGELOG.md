# Changelog

## 1.1.3

- List this plugin under `tools` in the Winc plugin catalog.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Plugin toolbar buttons for Build, Test and Run in build scripts and Java, Kotlin, Groovy and Scala
  files of Gradle projects.
- Command and menu titles no longer end with an ellipsis.

## 1.0.0

- First release.
- Build, Test, Clean, Run, Run Task…, Test Current Class, Tasks and Dependencies.
- Gradle Wrapper used when the project has one, and offline and plain console settings.
- javac and Kotlin errors in the editor for Build.
