# Go

English · [简体中文](README.zh-CN.md)

Run, test, build, vet and format Go code with the `go` command, show problems in the editor, and
insert common Go snippets. The plugin also provides the language server and the debugger for
Go.

## Requirements

The plugin starts `go`, and `sh` (macOS and Linux) or `powershell` (Windows) for the commands that
find a test or split arguments. Install the Go toolchain:

- **macOS:** `brew install go`, or the installer from go.dev/dl.
- **Linux:** the archive from go.dev/dl, or the distribution package, for example
  `sudo apt install golang-go`. Distribution packages are often older than the current release.
- **Windows:** the installer from go.dev/dl, or `winget install GoLang.Go`.

## Commands

| Command | What it does |
| ------- | ------------ |
| Go: Run File | Saves the current file and runs `go run <file>` in the terminal, from the file's folder. |
| Go: Run Package | Saves all files and runs `go run .` in the terminal, in the current file's folder. |
| Go: Run Package with Arguments | Like Run Package, and passes the program arguments you enter. |
| Go: Run Tests | Saves all files and runs `go test ./...` in the terminal, in the project folder. |
| Go: Test Current Package | Saves all files and runs `go test .` in the terminal, in the current file's folder. |
| Go: Test Function at Cursor | Finds the nearest `Test`, `Benchmark`, `Example` or `Fuzz` function at or above the cursor and runs `go test -run '^Name$' .` in the file's folder. Benchmarks run with `-bench '^Name$' -run '^$'`. |
| Go: Run Tests Matching Pattern | Asks for a pattern and runs `go test -run <pattern> ./...` in the project folder. |
| Go: Build | Saves all files and runs `go build ./...` in the background, in the project folder. |
| Go: Vet | Saves all files and runs `go vet ./...` in the background, in the project folder. |
| Go: Format All Files | Saves all files and runs `go fmt ./...` in the background, in the project folder. |
| Go: Generate | Saves all files and runs `go generate ./...` in the terminal, in the project folder. |
| Go: Mod Tidy | Saves all files and runs `go mod tidy` in the terminal, in the project folder. |

**Where they appear.** Run File is available for `.go` files. It has a toolbar button, the key binding
`ctrl+alt+n` in Go documents, and an entry in the file, tab and editor menus. The other commands
need `go.mod` in the project folder. Test Current Package and Go Vet also have toolbar buttons in Go
documents. Run Package, Run Package with Arguments and Test Current Package are in the file, tab
and editor menus, and Test Function at Cursor is in the editor menu. Run Tests, Run Tests Matching
Pattern, Build, Vet, Format All Files, Generate and Mod Tidy are in the folder menu of the file tree.

**Problems.** Build and Vet show compiler and vet messages such as
`sub/util.go:4:6: declared and not used: x`, also when vet prefixes them with `vet:`, as diagnostics
in the files. A new run replaces the previous results. In the terminal output of the other commands,
these messages, panic stack frames, and test failures in Test Current Package and Test Function at
Cursor become links. Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that line.

**Arguments.** Program arguments are split at spaces, and quotes are not interpreted. Inputs can be
remembered per project: tick "Remember these values for this project", and hold ⌥ (Alt on Windows
and Linux) when choosing the command to change them.

## Snippets

40 snippets. Type the prefix and pick the snippet from the completion list, or use Insert Snippet
in the command palette.

| Group | Prefixes |
| ----- | -------- |
| Program | `pkgm`, `main`, `mainrun`, `fn`, `meth`, `new` |
| Types | `st`, `iface`, `stringer`, `iota`, `jf`, `json` |
| Errors | `iferr`, `iferrw`, `iferrf`, `ife`, `errvar`, `eis`, `eas` |
| Control flow | `forr`, `fori`, `forn`, `sw`, `tsw`, `deff`, `recover` |
| Concurrency | `sel`, `ch`, `gof`, `wg`, `ctxt` |
| Web and files | `hf`, `server`, `readfile` |
| Output | `pf`, `pd` |
| Tests | `test`, `tdt`, `bench`, `example` |

## Language server and debugger

Language servers and debugging are off by default. When they are on, Winc uses this plugin for them
even while the plugin itself is off, and installs the plugin when it is needed.

**Language server.** Winc starts `gopls` for Go files.

**Debugger.** Winc starts Delve (`dlv`) and debugs the package of the current Go file or the
configurations of type `go` in `.winc/run.json`.

Winc shows the install command when a program is missing. A command of your own in the Winc settings
comes first.

## Known limits

- Run File compiles only the current file. A file that uses functions from other files of its
  package fails with `undefined`. Use Run Package for such files.
- Test failures printed by Run Tests and Run Tests Matching Pattern name files relative to their
  package, so the plugin does not turn them into links. Test Current Package and Test Function at
  Cursor run in the package folder and link them.
- Test Function at Cursor looks for top level functions only. Subtests started with `t.Run` run as
  part of their parent test.
- Mod Tidy and Generate may download modules or run programs named in `//go:generate` comments.
- The project folder must contain `go.mod`. Modules in subfolders and `go.work` workspaces are not
  detected.
- In a remote project the commands run on the remote host, which needs Go installed.
