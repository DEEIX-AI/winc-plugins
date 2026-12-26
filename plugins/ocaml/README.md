# OCaml

English · [简体中文](README.zh-CN.md)

Run OCaml files with the `ocaml` toplevel, and build, run, test and format dune projects.

## Requirements

The plugin starts `ocaml` and `dune`. Install OCaml with opam, the OCaml package manager, then
install dune:

| Platform | Install OCaml and dune |
| -------- | ---------------------- |
| macOS    | `brew install opam`, then `opam init` and `opam install dune`. Homebrew also offers `brew install ocaml dune` without opam |
| Linux    | Debian and Ubuntu: `sudo apt install opam`, then `opam init` and `opam install dune`. Fedora: `sudo dnf install opam`, then the same two steps |
| Windows  | `winget install OCaml.opam`, then `opam init` and `opam install dune`. opam supports Windows from version 2.2 |

Dune Format also needs ocamlformat (`opam install ocamlformat`) and a `.ocamlformat` file in the
project folder.

`ocaml` and `dune` must be on the `PATH` that Winc sees. opam adds its `bin` folder through
`eval $(opam env)`, which `opam init` offers to put in your shell configuration. On macOS, programs
installed after Winc started are found after Winc restarts.

## Commands

| Command            | Where                    | Shown when                         | What it does |
| ------------------ | ------------------------ | ---------------------------------- | ------------ |
| OCaml: Run File    | Plugin toolbar button, `ctrl+alt+n` key binding, file, tab and editor menus | `.ml` files | Saves the file and runs `ocaml <file>` in the terminal, from the file's folder, where you can type input |
| OCaml: Dune Build  | Plugin toolbar button in OCaml files, folder menu | Project has `dune-project`         | `dune build` in the background. Compiler errors appear in the editor |
| OCaml: Dune Exec   | Folder menu              | Project has `dune-project`         | Asks for an executable, then runs `dune exec <executable>` in the terminal |
| OCaml: Dune Test   | Plugin toolbar button in OCaml files, folder menu | Project has `dune-project`         | `dune test` in the terminal |
| OCaml: Dune Format | Folder menu              | Project has `dune-project`         | `dune fmt` in the terminal, which formats the project with ocamlformat |

The dune commands run in the project folder and save all files first.

**Dune Exec input.** The executable defaults to `./bin/main.exe`, the layout `dune init project`
creates. You can also enter the public name of an executable, as declared by `public_name` in a
`dune` file. The value is remembered per project. Hold ⌥ (Alt on Windows and Linux) when choosing
the command to change it.

**Problems.** Dune Build turns compiler locations such as `File "bin/main.ml", line 3, characters
9-10:` into diagnostics on that line. The message of the diagnostic is that location line, the
compiler message itself follows it in the output and in the failure notification. A new run
replaces the previous results. In the terminal output of the other commands, these locations and
backtrace lines such as `Called from Dune__exe__Main in file "bin/main.ml", line 5` become links.
Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that line.

## Known limits

- Run File uses the toplevel, which sees only the standard library. Files that use opam libraries
  need a dune project.
- The OCaml compiler prints the location and the message on separate lines, so every diagnostic is
  shown as an error and its text is the location line. Warnings that dune does not treat as errors
  also appear as errors.
- Dune Exec takes one executable without arguments.
- `dune fmt` reports a failure when it changed files, after it has applied the changes.
- The project folder must contain `dune-project`. Dune projects in subfolders are not detected.
- In a remote project the commands run on the remote host, which needs OCaml and dune installed.
