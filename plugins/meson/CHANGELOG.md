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

- Plugin toolbar buttons for Setup, Compile and Run Tests in `meson.build` and Meson option files,
  and for Compile in C and C++ files of Meson projects.

## 1.0.0

- Setup, Compile, Run Tests and List Targets for projects with `meson.build`.
- Compiler errors and warnings from GCC, Clang and MSVC, and Meson's own errors, in the editor.
- Settings for the build folder and the build type.
- English and Simplified Chinese interface text.
