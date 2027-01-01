# Blood

English · [简体中文](README.zh-CN.md)

Syntax highlighting and the language server for [Blood](https://github.com/anomalyco/blood), and
a debugger, and commands to run, build, check, test and lint Blood code. The highlighting follows the grammars in
the `editors` folder of the Blood repository.

## Requirements

Highlighting needs no programs. Everything else needs `blood`. Install Blood with the installer from
[its README](https://github.com/anomalyco/blood#get-started) and make sure `blood` is on `PATH`. The
installer puts it into `~/.blood/bin`.

Debugging also needs `lldb-dap`. On macOS it is part of Xcode and its Command Line Tools
(`xcode-select --install`). On Linux it is part of the LLDB package of the distribution.

Build, Check, Lint and the test commands run through a short script in `sh`, or PowerShell on
Windows. The script finds the project and writes full paths into the results.

## Commands

| Command | What it does |
| ------- | ------------ |
| Blood: Run File | Runs `blood run <file>` in the terminal. The file can be part of a project or a script of its own. |
| Blood: Test File | Runs `blood test <file>` in the terminal. |
| Blood: Run Project | Runs `blood run` in the terminal. |
| Blood: Build | Runs `blood build` in the background. |
| Blood: Check | Runs `blood check` in the background. |
| Blood: Run Tests | Runs `blood test` in the terminal. |
| Blood: Lint | Runs `blood lint` in the background. |

Every command saves all files first. The project is the one the current file belongs to, or the
clicked folder, so a project can also be in a subfolder of the opened folder. Run Project and Build
use the nearest `package.blood`, the other commands use the whole workspace when there is one.

**Where they appear.** Run File is available for `.blood` files. It has a plugin toolbar button, the
key binding `ctrl+alt+n` in Blood documents, and an entry in the file, tab and editor menus. The
other commands appear when the opened folder contains a Blood project, at most two folders deep. Test
File is in the file, tab and editor menus, the project
commands are in the folder menu of the file tree. Check and Run Tests also have plugin toolbar
buttons in Blood documents.

**Problems.** Build, Check and Lint show errors and lint findings in the files. Lint advice is
shown as a hint. A new run replaces the previous results. In the terminal output of the other commands, errors and failed assertions
become links. Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that line.

## Language server

Winc starts `blood lsp` for Blood files when language servers are on. It shows errors while you type
and provides hover, go to definition, symbols and folding. Blood does not offer completion, rename,
find references or formatting yet.

The project folder is the one with `workspace.blood`, otherwise the nearest one with
`package.blood`. A command of your own in the Winc settings comes first.

## Debugging

Open a `.blood` file of a package, click to the left of a line number to set a breakpoint, and start
debugging. No configuration is needed. Winc builds the package of the file with
`blood build --dev --symbols` into `~/.cache/winc-blood` and starts its program under LLDB. When the
build fails, the errors are in the output of the debug panel.

Winc 0.4.408 or later opens a terminal tab for the program, which shows its output and takes its
input.

To pass arguments, add a configuration to `.winc/run.json`.

```json
{
  "debug": [
    { "name": "Blood with arguments", "type": "blood", "args": ["--name", "value"] }
  ]
}
```

Start it with a file of the package open.

## Known limits

- Debugging is not available on Windows, where Blood does not write line information for debuggers.
  A script outside a package cannot be debugged.
- On a line with non-ASCII text, a result of Build, Check or Lint can be marked a few characters too
  far to the left. Blood counts characters and Winc counts bytes. The language server is not
  affected.
- In a remote project everything runs on the remote host, which needs Blood installed.
