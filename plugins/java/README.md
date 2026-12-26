# Java

English · [简体中文](README.zh-CN.md)

Run Java source files with the `java` launcher, check them with `javac` and try code in JShell,
without a build tool, and insert common Java snippets. For Maven and Gradle projects, install the
Maven or Gradle plugin as well.

## Requirements

The plugin starts these programs:

| Program      | Platform        | Used for     |
| ------------ | --------------- | ------------ |
| `java`       | All             | Run File     |
| `jshell`     | All             | Start JShell, Open File in JShell |
| `sh`         | macOS and Linux | Compile File, Run File with Arguments |
| `powershell` | Windows         | Compile File, Run File with Arguments |

Compile File runs `javac` from that script, and Run File with Arguments runs `java`. These programs
come with a JDK (a JRE alone has no
`javac`). Run File needs JDK 11 or later, and JDK 22 or later to use other source files of the
program. Install a JDK:

- **macOS:** `brew install --cask temurin`, or the installer from adoptium.net.
- **Linux:** the distribution package, for example `sudo apt install default-jdk` or
  `sudo dnf install java-latest-openjdk-devel`, or the archive from adoptium.net.
- **Windows:** `winget install EclipseAdoptium.Temurin.25.JDK`, or the installer from adoptium.net.
  Let the installer add the JDK to `PATH`.

## Commands

| Command | What it does |
| ------- | ------------ |
| Java: Run File | Saves all files and runs `java <file>` in the terminal, from the file's folder. |
| Java: Run File with Arguments | Like Run File, and passes the program arguments you enter to `main`. |
| Java: Compile File | Saves all files and runs `javac -d <temp folder> <file>` in the background, then shows errors and warnings in the editor. |
| Java: Open File in JShell | Saves the file and starts `jshell <file>` in the terminal, so the classes and methods of the file can be tried interactively. Type `/exit` to leave. |
| Java: Start JShell | Starts `jshell` in the terminal in the project folder. |

**Where they appear.** All commands are available for Java files. Run File has a toolbar button,
the key binding `ctrl+alt+n` in Java documents, and an entry in the file, tab and editor menus. Compile
File has a toolbar button and entries in the file, tab and editor menus. Run File with Arguments
and Open File in JShell are in the file, tab and editor menus. Start JShell is in the command
palette.

**Arguments.** Program arguments are split at spaces, and quotes are not interpreted. They can be
remembered per project: tick "Remember these values for this project", and hold ⌥ (Alt on Windows
and Linux) when choosing the command to change them.

**Run File.** The `java` launcher compiles the file in memory and runs its first top-level class,
so no class files are written. The program can read input typed in the terminal. From JDK 22, a
program can use classes from other `.java` files: the launcher finds them in the file's folder, or
under the source root given by the file's `package` declaration. Compile errors in the terminal
output, such as `/home/me/App.java:3: error: cannot find symbol`, and stack frames such as
`at App.main(App.java:5)` become links. Hold ⌘ (Ctrl on Windows and Linux) and click to open the file
at that line.

**Compile File.** The class files go to `winc-java/<file name>` in the system temporary folder, so
the project stays clean. Other classes of the program are found under the source root given by the
file's `package` declaration, for example `src/main/java` for `src/main/java/com/acme/App.java` in
package `com.acme`. `javac` runs with English messages, so the editor can tell errors from
warnings. Errors such as `App.java:12: error: cannot find symbol` and warnings such as
`App.java:7: warning: [removal] Integer(int) in Integer has been deprecated and marked for removal`
appear as diagnostics in the files. A new run replaces the previous results.

## Settings

| Setting | Default | Effect |
| ------- | ------- | ------ |
| All javac warnings | Off | Compile File passes `-Xlint:all`, which reports every lint warning, for example raw types and unchecked calls. When off, `javac` reports only its default warnings and prints a note for the others. |

## Snippets

37 snippets. Type the prefix and pick the snippet from the completion list, or use Insert Snippet
in the command palette. Types are named after the file. Snippets do not add imports.

| Group | Prefixes |
| ----- | -------- |
| Types | `class`, `record`, `interface`, `enum`, `sealed`, `exception` |
| Members | `main`, `psvm`, `ctor`, `method`, `pf`, `getset`, `equals`, `tostring`, `nn` |
| Control flow | `iter`, `fori`, `form`, `try`, `twr`, `switch` |
| Streams and collections | `stream`, `opt`, `lambda`, `list`, `map`, `sb`, `readlines` |
| Output and logging | `sout`, `serr`, `souf`, `soutv`, `logger`, `jul` |
| Concurrency | `vthreads` |
| Tests (JUnit 5) | `test`, `testclass`, `athrows` |

## Known limits

- Libraries (JAR files) are not on the class path, so Run File and Compile File report their
  imports as errors. Use the Maven or Gradle plugin for projects with dependencies.
- Compile File finds other classes only when the folders match the `package` declarations.
- Run File runs the first top-level class of the file.
- JShell does not accept a `package` declaration, so Open File in JShell reports an error for files
  that have one and loads the rest.
- Stack frame links in Run File output point into the file's folder, so frames of classes from
  other folders do not open.
- In a remote project the commands run on the remote host, which needs a JDK installed.
