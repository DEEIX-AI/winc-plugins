# Swift

English · [简体中文](README.zh-CN.md)

Run single Swift files, and build, run and test Swift packages with the `swift` command.

## Requirements

The plugin starts only `swift`. Install a Swift toolchain:

- **macOS:** Xcode, or the Command Line Tools (`xcode-select --install`). XCTest needs the full
  Xcode. Swift Testing works with both.
- **Linux:** the toolchain from swift.org/install, for example with `swiftly`. Follow the
  instructions there for your distribution.
- **Windows:** the toolchain from swift.org/install, or `winget install Swift.Toolchain`. It needs
  the Visual Studio C++ build tools listed on that page.

## Commands

| Command | What it does |
| ------- | ------------ |
| Swift: Run File | Saves the current file and runs `swift <file>` in the terminal, from the file's folder. |
| Swift: Build | Saves all files and runs `swift build` in the background, in the project folder. |
| Swift: Run Package | Saves all files and runs `swift run` in the terminal, in the project folder. |
| Swift: Run Tests | Saves all files and runs `swift test` in the terminal, in the project folder. |
| Swift: Resolve Dependencies | Saves all files and runs `swift package resolve` in the terminal, in the project folder. |

**Where they appear.** Run File is available for `.swift` files. It has a plugin toolbar button,
the key binding `ctrl+alt+n` in Swift documents, and an entry in the file, tab and editor menus. The
other commands need `Package.swift` in the project folder, and they are in the folder menu of the
file tree. Build and Run Tests also have plugin toolbar buttons in Swift documents.

**Problems.** Build shows compiler errors and warnings such as
`Sources/App/Math.swift:4:12: error: cannot find 'missing' in scope` as diagnostics in the files. A
new run replaces the previous results. In the terminal output of the other commands, these
messages and XCTest failures such as `Tests/AppTests/AppTests.swift:6: error: ...` become links.
Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that line.

## Known limits

- Run File runs the file as a script. It cannot import other files or targets of a package. Use Run
  Package for package code.
- Run Package needs a single executable product. With several, run `swift run <name>` in the
  terminal.
- Swift Testing reports failures with the file name only, for example `AppTests.swift:9:5`, so the
  plugin does not turn them into links.
- Build and Run Package may download dependencies the first time.
- The project folder must contain `Package.swift`. Packages in subfolders and Xcode projects are not
  detected.
- In a remote project the commands run on the remote host, which needs Swift installed.
