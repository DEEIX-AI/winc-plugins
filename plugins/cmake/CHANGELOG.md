# Changelog

## 1.2.1

- List this plugin under `tools` in the Winc plugin catalog.

## 1.2.0

- A setting that makes Configure and Build, also on the toolbar, use the presets of the project.
- Choose the preset from a menu that lists the presets of the project.
- Requires Winc 0.3.539 or later.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Plugin toolbar buttons for Configure, Build and Run Tests in `CMakeLists.txt` and `.cmake` files,
  and for Build in C and C++ files of CMake projects.
- Command and menu titles no longer end with an ellipsis.

## 1.0.0

- Configure, Build, Build Target, Clean, Run Tests (ctest), Install and Run Executable for projects with `CMakeLists.txt`.
- Configure Preset and Build Preset for projects with `CMakePresets.json` or `CMakeUserPresets.json`.
- Build errors and warnings from GCC, Clang, MSVC and CMake in the editor.
- Settings for the generator, the build folder and the build type.
- English and Simplified Chinese interface text.
