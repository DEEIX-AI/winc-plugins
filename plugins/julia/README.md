# Julia

English · [简体中文](README.zh-CN.md)

Run Julia files and projects, instantiate project environments and run package tests with the
`julia` command.

## Requirements

The plugin starts only `julia`. Install Julia with juliaup, the official installer:

- **macOS and Linux:** `curl -fsSL https://install.julialang.org | sh`, or `brew install juliaup`
  on macOS.
- **Windows:** `winget install --name Julia --id 9NJNWW8PVKMN -e -s msstore`, or Julia from the
  Microsoft Store.

juliaup puts `julia` on `PATH` and keeps it up to date.

## Commands

| Command | What it does |
| ------- | ------------ |
| Julia: Run File | Saves the current file and runs `julia <file>` in the terminal, from the file's folder. |
| Julia: Run Project | Saves all files and runs `julia --project=@. <entry file>` in the terminal, in the project folder. |
| Julia: Instantiate Project | Saves all files and runs `julia --project -e "using Pkg; Pkg.instantiate()"` in the terminal, in the project folder. |
| Julia: Run Tests | Saves all files and runs `julia --project -e "using Pkg; Pkg.test()"` in the terminal, in the project folder. |

**Where they appear.** Run File is available for `.jl` files. It has a button on the plugin
toolbar, the key binding `ctrl+alt+n` in Julia documents, and an entry in the file, tab and editor
menus. The other commands need `Project.toml` in the project folder and are in the folder menu of
the file tree. In such a project, Julia files also show a Run Package Tests button for Run Tests on
the plugin toolbar.

**Environments.** Run File uses the default environment, so it suits scripts that need only the
standard library and packages installed globally. Run Project, Instantiate Project and Run Tests use
the environment described by the project's `Project.toml`. Instantiate Project downloads and
installs the packages listed in `Manifest.toml`, or resolves them from `Project.toml` when there is
no manifest.

**Entry file.** Run Project asks for the entry file the first time. The default is the first of
`main.jl`, `run.jl`, `app.jl`, `src/main.jl`, `scripts/main.jl` and `scripts/run.jl` that exists.
The choice is remembered for the project. Hold ⌥ (Alt on Windows and Linux) while choosing the
command to change it.

**Problems.** In the terminal output, stack frames such as `@ Main /home/me/proj/src/run.jl:3`,
`in expression starting at main.jl:7`, parse errors such as `# Error @ bad.jl:2:5` and test failures
such as `Test Failed at test/runtests.jl:5` become links. Hold ⌘ (Ctrl on Windows and Linux) and
click to open the file at that line.

## Known limits

- Run Tests runs the tests of a package, so `Project.toml` needs `name` and `uuid` entries and the
  tests live in `test/runtests.jl`.
- Julia prints files under the home folder as `~/...` in stack traces. These frames may not become
  links.
- Julia starts slowly the first time a package is loaded in a session, because it compiles code.
- In a remote project the commands run on the remote host, which needs Julia installed.
