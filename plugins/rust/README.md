# Rust

English · [简体中文](README.zh-CN.md)

Run, build, test, lint and format Cargo projects, run single Rust files with `rustc`, show compiler
errors and warnings in the editor, and insert common Rust snippets.

## Requirements

The plugin starts `cargo`, and `sh` (macOS and Linux) or `powershell` (Windows) for the commands
that take several steps, which also start `rustc`. Install Rust with [rustup](https://rustup.rs):

| Platform      | Install Rust                                                                        |
| ------------- | ----------------------------------------------------------------------------------- |
| macOS, Linux  | `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \| sh`, or `brew install rustup` and then `rustup-init` on macOS |
| Windows       | `winget install Rustlang.Rustup`. The MSVC toolchain also needs the Visual Studio Build Tools, which rustup offers to install |

Cargo Clippy needs the Clippy component and Cargo Format needs rustfmt: `rustup component add
clippy rustfmt`. Both are included in the default rustup profile. Cargo Add needs Cargo 1.62 or
later.

`cargo` and `rustc` must be on the `PATH` that Winc sees, usually `~/.cargo/bin`. On macOS,
programs installed after Winc started are found after Winc restarts.

## Commands

| Command                    | Where                    | Shown when                      | What it does |
| -------------------------- | ------------------------ | ------------------------------- | ------------ |
| Run                        | Toolbar button, `ctrl+alt+n`, file, tab and editor menus | `.rs` files | Saves all files and runs the current file in the terminal. A file outside a Cargo package is compiled with `rustc`, like Run File with rustc. In a package, `examples/<name>.rs` runs with `cargo run --example <name>`, `src/bin/<name>.rs` with `cargo run --bin <name>`, and other files run the main binary of the package |
| Run File with rustc        | File, tab and editor menus | `.rs` files | Saves the file, compiles it with `rustc --edition <edition>` into the system temporary folder (`$TMPDIR/winc-rust/<name>` or `%TEMP%\winc-rust\<name>.exe`) and runs it in the terminal. The program runs in the folder of the file |
| Run Current Example or Bin | File, tab and editor menus | `.rs` files in a project with `Cargo.toml` | Runs the example or binary target of the current file, and reports other files as not being an example or a binary |
| Test Current File          | Toolbar button, file, tab and editor menus | `.rs` files in a project with `Cargo.toml` | Runs the tests of the current file in the terminal: `cargo test --test <name>` for `tests/<name>.rs`, `--lib` for `src/lib.rs`, `--bins` for `src/main.rs`, and `cargo test <module>::` for a module such as `src/net/http.rs` |
| Test Function at Cursor    | Editor menu              | `.rs` files in a project with `Cargo.toml` | Finds the nearest `fn` at or above the cursor and runs `cargo test <name>`, with `--test <file>` for integration tests |
| Cargo Run                  | Folder menu              | Project has `Cargo.toml`        | `cargo run` in the terminal |
| Cargo Run with Arguments   | Folder menu              | Project has `Cargo.toml`        | `cargo run -- <arguments>` in the terminal, with the arguments you enter |
| Cargo Build                | Folder menu              | Project has `Cargo.toml`        | `cargo build` in the background. Errors and warnings appear in the editor |
| Cargo Build Release        | Folder menu              | Project has `Cargo.toml`        | `cargo build --release` in the background, with errors and warnings in the editor |
| Cargo Test                 | Folder menu              | Project has `Cargo.toml`        | `cargo test` in the terminal |
| Cargo Check                | Folder menu              | Project has `Cargo.toml`        | `cargo check --all-targets` in the background, with errors and warnings in the editor |
| Cargo Clippy               | Toolbar button, folder menu | Project has `Cargo.toml`     | `cargo clippy --all-targets` in the background, with lints in the editor |
| Cargo Format               | Folder menu              | Project has `Cargo.toml`        | `cargo fmt` in the background, which formats every file of the package or workspace |
| Cargo Doc                  | Folder menu              | Project has `Cargo.toml`        | `cargo doc --open` in the background, then opens the documentation in the browser |
| Cargo Add Dependency       | Folder menu              | Project has `Cargo.toml`        | Asks for crates and runs `cargo add` in the terminal, for example `serde --features derive` or `tokio@1 --features full` |

All Cargo commands save all files first. Build, Build Release, Check and Clippy pass
`--message-format=short` so that each problem is one `file:line:column` line.

**Problems.** Background commands show errors and warnings with their codes, such as `E0308`, in
the editor. In the terminal, the `--> src/main.rs:5:38` lines of compiler messages and the location
of a panic, such as `thread 'tests::adds' panicked at src/lib.rs:10:9`, become links. Hold ⌘ (Ctrl
on Windows and Linux) and click to open the file at that line.

**Arguments.** Program arguments and crates are split at spaces, and quotes are not interpreted.
Program arguments can be remembered per project: tick "Remember these values for this project",
and hold ⌥ (Alt on Windows and Linux) when choosing the command to change them.

## Settings

| Setting                  | Values                         | Default   |
| ------------------------ | ------------------------------ | --------- |
| Edition for single files | Rust 2015, 2018, 2021, 2024    | Rust 2024 |
| Pedantic Clippy lints    | On or off. Adds `-W clippy::pedantic` to Cargo Clippy | Off |

The edition applies only to files compiled with `rustc`. Cargo projects use the edition in
`Cargo.toml`. Rust 2024 needs Rust 1.85 or later.

## Snippets

40 snippets. Type the prefix and pick the snippet from the completion list, or use Insert Snippet
in the command palette.

| Group | Prefixes |
| ----- | -------- |
| Functions | `fn`, `pfn`, `afn`, `new`, `mainr`, `tokio`, `closure` |
| Types | `struct`, `derive`, `impl`, `implt`, `trait`, `enum`, `errenum`, `display`, `from`, `default`, `builder` |
| Control flow | `match`, `matchr`, `iflet`, `whilelet`, `letelse`, `for` |
| Collections | `iter`, `vec`, `hashmap`, `hmfrom`, `unwrapor` |
| Output | `println`, `eprintln`, `pd`, `dbg` |
| Tests | `tmod`, `test`, `ttest` |
| Items | `mod`, `use`, `const`, `static` |

## Language server and debugger

Language servers and debugging are off by default. When they are on, Winc uses this plugin for them
even while the plugin itself is off, and installs the plugin when it is needed.

**Language server.** Winc starts `rust-analyzer` for Rust files. `rust-glancer` can be chosen
instead.

**Debugger.** Winc starts `lldb-dap` and debugs a built program with the configurations of type
`lldb` in `.winc/run.json`. Winc can generate one from the current file. Winc
0.4.408 or later opens a terminal tab for the output and the input of the program. Windows needs
LLDB 23 or newer for this.

Winc shows the install command when a program is missing. A command of your own in the Winc settings
comes first.

## Known limits

- Run File with rustc compiles one file and links no crates. Code that uses dependencies from
  `Cargo.toml` needs Run or Cargo Run.
- Run uses the main binary of the package for files that are not an example or a binary, unless
  `Cargo.toml` sets `default-run`. Cargo Run and Cargo Run with Arguments fail when a package has
  several binaries and no `default-run`.
- Target names are derived from the file path. Targets renamed or moved with `[[example]]`,
  `[[bin]]` or `[[test]]` in `Cargo.toml` are not recognized.
- Test Function at Cursor filters by the function name only, so tests with the same name in other
  modules run too. When the nearest function is not a test, the filter usually matches no test.
- Test Current File filters a module by its path, such as `net::http::`, so a module with the same
  path suffix in another crate of the package runs too.
- Commands for the current file appear for every `.rs` file in a Cargo project, because the menu
  conditions cannot test the folder of a file.
- Cargo Run, Cargo Test and the other folder commands run in the project folder. In a workspace whose
  root is not the project folder, Cargo uses the package or workspace found from there.
- Problems from the background commands use paths relative to the workspace root. They appear in
  the right files when the Winc project is the workspace root, or a package that is not a member of a
  larger workspace.
