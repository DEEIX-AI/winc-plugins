# Scala

English · [简体中文](README.zh-CN.md)

Run Scala files with Scala CLI, format them with Scalafmt, and compile, run and test sbt projects.
Scala CLI is the official Scala runner, and from Scala 3.5 the `scala` command is Scala CLI.

## Requirements

| Program   | Used for          | Windows program |
| --------- | ----------------- | --------------- |
| scala-cli | Run File          | `scala-cli.exe` |
| sbt       | the sbt commands  | `sbt.bat`       |
| scalafmt  | Format Document   | `scalafmt.exe` or `scalafmt.bat` |

Install only what you use. sbt needs a JDK, and Scala CLI downloads one when none is found.

- **macOS:** `brew install Virtuslab/scala-cli/scala-cli` and `brew install sbt`, or Coursier
  (`cs setup`, see get-coursier.io), which installs a JDK, Scala CLI and sbt together.
- **Linux:** the install script or package from scala-cli.virtuslab.org, and sbt from scala-sbt.org,
  or Coursier as above.
- **Windows:** the Scala CLI installer from scala-cli.virtuslab.org and the sbt installer from
  scala-sbt.org. Both add their folders to `PATH`.

For Scalafmt, download the native program for your system from
github.com/scalameta/scalafmt/releases and put it on `PATH` as `scalafmt` (`scalafmt.exe` on
Windows). The version that Coursier installs starts a JVM for every run, which can take longer than
the 3 seconds Winc allows when it formats on save. Format Document allows more time. On Windows,
Coursier installs `scalafmt.bat`. To use it, set Scalafmt on Windows to `scalafmt.bat` in the
settings of the plugin.

## Commands

| Command | What it does |
| ------- | ------------ |
| Scala: Run File | Saves the current file and runs `scala-cli run <file>` in the terminal, from the file's folder. Works for `.scala` files with a main method and `.sc` scripts. |
| Scala: sbt Compile | Saves all files and runs `sbt --batch compile` in the background, in the project folder. |
| Scala: sbt Run | Saves all files and runs `sbt run` in the terminal, in the project folder. |
| Scala: sbt Test | Saves all files and runs `sbt test` in the terminal, in the project folder. |

**Where they appear.** Run File is available for `.scala` and `.sc` files. It has a plugin toolbar
button, the key binding `ctrl+alt+n` in Scala documents, and an entry in the file, tab and editor
menus. The sbt commands need `build.sbt` in the project folder and are in the folder menu of the
file tree. sbt Compile and sbt Test also have plugin toolbar buttons in Scala documents.

**Problems.** sbt Compile shows compiler messages as diagnostics in the files, with errors and
warnings told apart. Both forms are understood: Scala 2 and Java messages such as
`[error] /path/Main.scala:3:5: not found: value foo`, and Scala 3 headers such as
`[error] -- [E006] Not Found Error: /path/Main.scala:3:2`, where the diagnostic shows the error kind
and code. A new run replaces the previous results. In the terminal, the same messages become links,
as do Scala CLI positions such as `[error] ./Hello.scala:3:3`, stack trace lines of Run File and
MUnit failures in sbt Test. Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that
line.

**Formatting.** Format Document and format on save run `scalafmt` on `.scala` and `.sc` files. The
project needs a `.scalafmt.conf` with a `version`, in the folder of the file or at the root of the
Git repository. A formatting command of your own in the Winc settings takes precedence.

## Settings

| Setting | Values | Default |
| ------- | ------ | ------- |
| Scalafmt on Windows | `scalafmt.exe`, `scalafmt.bat` | `scalafmt.exe` |

## Known limits

- The native Scalafmt formats only when its version equals the `version` in `.scalafmt.conf`.
- Format Document uses Scalafmt even when a language server such as Metals can format the file.
- Run File compiles only the current file and the files it names with `//> using file`. A file that
  uses classes from other files of an sbt project fails to compile. Use sbt Run for such files.
- Scala CLI keeps its build files in a `.scala-build` folder next to the file.
- Scala 3 prints the text of a message on the lines after its header, so a diagnostic shows the error
  kind, for example `Not Found Error`. The full text is in the notification when the build fails.
- ScalaTest names failing files without a folder, so its failures do not become links.
- sbt Run starts the main class of the project. When there are several, sbt asks which one to run in
  the terminal.
- Scala CLI and sbt download libraries, compilers and, for Scala CLI, a JDK on first use.
- The project folder must contain `build.sbt`. Projects in subfolders are not detected.
- In a remote project the commands run on the remote host, which needs the tools installed.
