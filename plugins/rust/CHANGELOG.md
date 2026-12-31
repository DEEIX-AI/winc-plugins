# Changelog

## 1.2.3

- Read input of a debugged program from a terminal tab. Needs Winc 0.4.408 or later, and LLDB 23 or newer on Windows.

## 1.2.2

- Fix running a Cargo project that has `src/main.rs` on Windows.

## 1.2.1

- List this plugin under `languages`, `debuggers`, `snippets` in the Winc plugin catalog.

## 1.2.0

- Provide the Rust language servers.
- Provide the LLDB debugger for Rust.
- Requires Winc 0.4.0 or later.

## 1.1.3

- The iterator chain snippet offers a list of adapters.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Run, on the toolbar and `ctrl+alt+n`, compiles files outside a Cargo package with `rustc` and runs
  the example, binary or main binary of files inside a package with Cargo.
- Test Current File and Test Function at Cursor run the tests of the current file, module or
  function.
- Cargo Run with Arguments, Cargo Build Release, Cargo Format and Cargo Add Dependency.
- Cargo Check and Cargo Clippy now cover all targets, including tests and examples. The Pedantic
  Clippy lints setting adds `clippy::pedantic`.
- Compiler message locations and panic locations in the terminal are links.
- Toolbar buttons for Run, Test Current File and Cargo Clippy.
- Run File is now named Run File with rustc.
- 40 snippets.

## 1.0.0

- Cargo Run, Cargo Build, Cargo Test, Cargo Check, Cargo Clippy and Cargo Doc for projects with `Cargo.toml`.
- Build, Check and Clippy show errors, warnings and lints in the editor.
- Run Current Example or Bin runs the example or binary target of the current file.
- Run File compiles a single `.rs` file with `rustc` and runs it in the terminal, with an edition setting.
- Tab bar button and `ctrl+alt+n` for Run File in Rust files.
- English and Simplified Chinese interface text.
