# Nim

English · [简体中文](README.zh-CN.md)

Compile and run Nim files with `nim r`, and build and test nimble packages, with compiler errors
and warnings in the editor.

## Requirements

The plugin starts `nim` and `nimble`. Nim installations include nimble.

| Platform | Install Nim |
| -------- | ----------- |
| macOS    | `brew install nim` |
| Linux    | choosenim, as described on nim-lang.org/install, or the distribution package, for example `sudo apt install nim`. Distribution packages are often older than the current release |
| Windows  | The zip archive from nim-lang.org/install, then add its `bin` folder to `PATH`, or choosenim. Nim needs a C compiler, and the archive's `finish.exe` offers to install MinGW-w64 |

Nim compiles through C, so a C compiler must be installed: Xcode command line tools on macOS
(`xcode-select --install`), GCC or Clang on Linux, MinGW-w64 on Windows. `nim` and `nimble` must be
on the `PATH` that Winc sees, usually `~/.nimble/bin` with choosenim. On macOS, programs installed
after Winc started are found after Winc restarts.

## Commands

| Command           | Where                    | Shown when                 | What it does |
| ----------------- | ------------------------ | -------------------------- | ------------ |
| Nim: Run File     | Plugin toolbar button, file, tab and editor menus | `.nim` files | Saves the file and runs `nim r --hints:off <file>` in the terminal, from the file's folder, where you can type input. Nim compiles into its cache folder, not next to the file |
| Nim: Nimble Build | Plugin toolbar button in `.nim` files, folder menu | Project has a `.nimble` file | `nimble build` in the background. Errors and warnings appear in the editor |
| Nim: Nimble Test  | Plugin toolbar button in `.nim` files, folder menu | Project has a `.nimble` file | `nimble test` in the terminal |

The nimble commands run in the project folder and save all files first.

Run File also has the key binding `ctrl+alt+n` in `.nim` files. In a Nimble project, `.nim` files
show Run File, Build with Nimble and Run Nimble Tests on the plugin toolbar.

**Problems.** Nimble Build shows compiler messages such as `src/demo.nim(4, 10) Error: undeclared
identifier: 'x'` as diagnostics with their severity: errors, warnings and hints. A new run replaces
the previous results. In the terminal output of the other commands, these messages, failed
`unittest` checks and traceback lines such as `/home/u/demo/src/demo.nim(12) demo` become links.
Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that line.

## Known limits

- Run File passes `--hints:off`, so compiler hints such as unused variables are not printed. Nimble
  Build keeps them.
- Lines such as `template/generic instantiation of foo from here`, which point at the caller of a
  failing template, appear as errors.
- Nimble Build may download missing dependencies.
- The project folder must contain the `.nimble` file. Packages in subfolders are not detected.
- In a remote project the commands run on the remote host, which needs Nim installed.
