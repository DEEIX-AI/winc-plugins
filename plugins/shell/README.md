# Shell Scripts

English · [简体中文](README.zh-CN.md)

Run sh, bash, zsh and PowerShell scripts from Winc, and check shell scripts with ShellCheck.

## Requirements

The plugin starts these programs:

| Program      | Platform        | Used for                                         |
| ------------ | --------------- | ------------------------------------------------ |
| `sh`         | macOS and Linux | Run File, which starts the script's interpreter  |
| `bash`, `zsh`, `ksh`, `env` | macOS and Linux | Interpreters that Run File starts for a script |
| `pwsh`       | macOS and Linux | Run File for `.ps1` scripts                      |
| `powershell` | Windows         | Run File for `.ps1` scripts                      |
| `shellcheck` | All             | Check with ShellCheck                            |

`sh` and Windows PowerShell come with the system. bash and zsh come with macOS and most Linux
distributions. Install the others only if you use them:

- **ShellCheck** is required for Check with ShellCheck. On macOS run `brew install shellcheck`. On
  Linux use the distribution package, for example `sudo apt install shellcheck` or
  `sudo dnf install ShellCheck`. On Windows run `winget install koalaman.shellcheck` or
  `scoop install shellcheck`.
- **PowerShell 7** (`pwsh`) is needed to run `.ps1` scripts on macOS and Linux. On macOS run
  `brew install powershell`. On Linux follow the instructions at learn.microsoft.com/powershell.

## Commands

| Command | What it does |
| ------- | ------------ |
| Shell: Run File | Saves the current file and runs it in the terminal, from the file's folder. |
| Shell: Check with ShellCheck | Saves the current file and runs `shellcheck -f gcc <file>` in the background. |

**Where they appear.** Run File is available for shell scripts and PowerShell scripts. It has a
plugin toolbar button, the key binding `ctrl+alt+n` in these documents, and an entry in the file,
tab and editor menus. Check with ShellCheck is available for shell scripts and has a plugin toolbar
button and an entry in the same menus. Winc recognizes shell scripts by the extensions `.sh`, `.bash`, `.zsh`, `.ksh` and `.ash`,
by names such as `.bashrc` and `.zshrc`, and by the interpreter in the first line of an open file.

**Choosing the interpreter.** On macOS and Linux, Run File reads the first line of the script. When
it is a shebang such as `#!/usr/bin/env bash` or `#!/bin/zsh`, the script runs with that
interpreter, whether or not the file is executable. As on Linux, everything after the interpreter
is passed as a single argument, so `#!/bin/bash -eu` and `#!/usr/bin/env -S bash -e` work. Without
a shebang the extension decides: `.bash` runs with bash, `.zsh` with zsh, `.ksh` with ksh and
everything else with sh. `.bashrc` and similar files run with bash, `.zshrc` and similar files with
zsh.

**PowerShell.** `.ps1` scripts run with `pwsh -NoProfile -File` on macOS and Linux and with
`powershell -NoProfile -ExecutionPolicy Bypass -File` on Windows. `-ExecutionPolicy Bypass` applies
only to that run, so that the script runs on Windows computers where the default policy blocks
scripts. A policy set by Group Policy still takes precedence. Module files (`.psm1`) and data files
(`.psd1`) cannot be run.

**Problems.** Check with ShellCheck shows its findings, such as
`deploy.sh:3:6: note: Double quote to prevent globbing and word splitting. [SC2086]`, as diagnostics
in the file, with the ShellCheck code. Errors, warnings and notes keep their level. A new run
replaces the previous results. In the terminal output of Run File, error lines such as
`deploy.sh: line 3: foo: command not found` (bash), `deploy.sh: 3: foo: not found` (dash),
`deploy.sh:3: command not found: foo` (zsh) and PowerShell locations such as
`At C:\scripts\deploy.ps1:3 char:1` become links. Hold ⌘ (Ctrl on Windows and Linux) and click to
open the file at that line.

## Known limits

- On Windows, Run File only runs `.ps1` scripts. To run shell scripts, open the project in WSL,
  where the commands run on Linux.
- Run File runs whatever interpreter the shebang names. The programs listed above cover the usual
  shebangs. Other interpreters, for example `dash` or `python3`, also start when a shebang names
  them.
- Run File passes no arguments to the script.
- ShellCheck supports sh, bash, dash and ksh. It reports an error for zsh scripts.
- When Check with ShellCheck finds problems it exits with a nonzero status, so Winc also shows a
  notification with the number of problems.
- In a remote project the commands run on the remote host, which needs the interpreters and
  ShellCheck installed.
