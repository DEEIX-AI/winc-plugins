# Zig

English · [简体中文](README.zh-CN.md)

Run Zig files, and build, run, test and format Zig projects with the `zig` command.

## Requirements

The plugin starts only `zig`. Install Zig:

- **macOS:** `brew install zig`, or the archive from ziglang.org/download.
- **Linux:** the archive from ziglang.org/download, unpacked into a folder on `PATH`. Distribution
  packages are often older than the current release.
- **Windows:** `winget install zig.zig`, or the archive from ziglang.org/download with its folder
  added to `PATH`.

Zig changes between releases, so a project may need the exact Zig version it was written for.

## Commands

| Command | What it does |
| ------- | ------------ |
| Zig: Run File | Saves the current file and runs `zig run <file>` in the terminal, from the file's folder. |
| Zig: Build | Saves all files and runs `zig build` in the background, in the project folder. |
| Zig: Build and Run | Saves all files and runs `zig build run` in the terminal, in the project folder. |
| Zig: Run Tests | Saves all files and runs `zig build test` in the terminal, in the project folder. |
| Zig: Format Project | Saves all files and runs `zig fmt .` in the terminal, in the project folder. It rewrites the Zig files in place and lists the files it changed. |

**Where they appear.** Run File is available for `.zig` files. It has a plugin toolbar button, the
key binding `ctrl+alt+n` in Zig documents, and an entry in the file, tab and editor menus. The other
commands need `build.zig` in the project folder and are in the folder menu of the file tree. Build
and Run Tests also have plugin toolbar buttons in Zig documents.

**Problems.** Build shows compiler messages such as
`src/main.zig:3:5: error: use of undeclared identifier 'foo'` as diagnostics in the files, with
errors, warnings and notes told apart. A new run replaces the previous results. In the terminal
output of the other commands, these messages and the file lines of stack traces become links. Hold
⌘ (Ctrl on Windows and Linux) and click to open the file at that line.

## Known limits

- Build and Run and Run Tests use the `run` and `test` steps that `zig init` creates. A `build.zig`
  without these steps makes the commands fail with a message from `zig build`.
- Build, Build and Run and Run Tests may download the dependencies listed in `build.zig.zon`.
- The project folder must contain `build.zig`. Projects in subfolders are not detected.
- In a remote project the commands run on the remote host, which needs Zig installed.
