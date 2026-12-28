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

- Plugin toolbar buttons for Build All and Test All in `BUILD`, `BUILD.bazel`, `WORKSPACE`,
  `MODULE.bazel` and `.bzl` files of Bazel projects.
- Command and menu titles no longer end with an ellipsis.

## 1.0.0

- Build All, Test All, Build Target and Run Target for projects with `MODULE.bazel`, `WORKSPACE` or `WORKSPACE.bazel`.
- Uses `bazelisk` when it is installed, otherwise `bazel`.
- Compiler errors and warnings from GCC, Clang and MSVC, and Bazel's own errors, in the editor.
- English and Simplified Chinese interface text.
