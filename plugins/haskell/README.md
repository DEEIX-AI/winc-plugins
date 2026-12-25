# Haskell

English · [简体中文](README.zh-CN.md)

Run Haskell files with `runghc`, and build, run and test Cabal and Stack projects.

## Requirements

| Program  | Used for                     |
| -------- | ---------------------------- |
| runghc   | Run File, comes with GHC     |
| cabal    | the Cabal commands           |
| stack    | the Stack commands           |

Install only what you use. GHCup installs GHC, cabal and Stack on all three systems:

- **macOS and Linux:** follow the instructions at www.haskell.org/ghcup, then run `ghcup tui` to
  pick the tools. On macOS, `brew install ghc cabal-install haskell-stack` works too.
- **Windows:** run the PowerShell command shown at www.haskell.org/ghcup. Stack also has its own
  installer at haskellstack.org.

## Commands

| Command | What it does |
| ------- | ------------ |
| Haskell: Run File | Saves the current file and runs `runghc <file>` in the terminal, from the file's folder. |
| Haskell: Cabal Build | Saves all files and runs `cabal build` in the background, in the project folder. |
| Haskell: Cabal Run | Saves all files and runs `cabal run` in the terminal, in the project folder. |
| Haskell: Cabal Test | Saves all files and runs `cabal test --test-show-details=direct` in the terminal, in the project folder, so test output appears as it runs. |
| Haskell: Stack Build | Saves all files and runs `stack build` in the background, in the project folder. |
| Haskell: Stack Run | Saves all files and runs `stack run` in the terminal, in the project folder. |
| Haskell: Stack Test | Saves all files and runs `stack test` in the terminal, in the project folder. |

**Where they appear.** Run File is available for `.hs` and `.lhs` files. It has a button on the
plugin toolbar, the key binding `ctrl+alt+n` in Haskell documents, and an entry in the file, tab and
editor menus. The Cabal commands need a `.cabal` file or `cabal.project` in the project folder, and
the Stack commands need `stack.yaml`. A Stack project that also has a `.cabal` file shows both.
These commands are in the folder menu of the file tree. In Haskell files of a Cabal project, the
plugin toolbar also shows Cabal Build and Cabal Test. The Stack commands have no toolbar buttons.

**Problems.** Cabal Build and Stack Build show GHC messages such as
`src/Lib.hs:12:5: error: [GHC-88464]` as diagnostics in the files, with errors and warnings told
apart and the GHC error code attached. A new run replaces the previous results. In the terminal
output of the other commands, these messages, runtime errors that name a source position and
`called at` lines of call stacks become links. Hold ⌘ (Ctrl on Windows and Linux) and click to open
the file at that line.

## Known limits

- GHC prints the text of a message on the lines after its position, so a diagnostic shows only the
  first line, for example `error: [GHC-88464]`. The full text is in the notification when the build
  fails, and the GHC code can be looked up at errors.haskell.org.
- Run File uses only the packages known to GHC itself. A file that imports packages from a Cabal or
  Stack project fails with `Could not find module`. Use Cabal Run or Stack Run for such files.
- Cabal Run needs a project with a single executable. With several executables cabal asks for a
  target and the command fails. Stack Run starts the first executable of the project.
- In a Cabal project with several packages, GHC names files relative to each package folder, so
  diagnostics and links only find files of a package in the project folder itself.
- The first build may download packages, and Stack may also download GHC.
- The project folder must contain the `.cabal` file, `cabal.project` or `stack.yaml`. Projects in
  subfolders are not detected.
- In a remote project the commands run on the remote host, which needs the tools installed.
