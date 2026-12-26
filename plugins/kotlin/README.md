# Kotlin

English · [简体中文](README.zh-CN.md)

Compile and run single Kotlin files and run Kotlin scripts with `kotlinc`. Kotlin projects that
build with Gradle are covered by the Gradle plugin.

## Requirements

The plugin starts these programs:

| Program      | Platform        | Used for                                   |
| ------------ | --------------- | ------------------------------------------ |
| `kotlinc`    | macOS and Linux | Run Script                                 |
| `sh`         | macOS and Linux | Run File, which then starts `kotlinc` and `java` |
| `powershell` | Windows         | Run File and Run Script, which start `kotlinc` and `java` |

`sh` and Windows PowerShell come with the system. Install a JDK so that `java` is on
`PATH`, then the Kotlin command line compiler:

- **macOS:** `brew install kotlin`, or `sdk install kotlin` with SDKMAN.
- **Linux:** `sdk install kotlin` with SDKMAN, or the `kotlin-compiler-<version>.zip` archive from
  the Kotlin releases on GitHub, with its `bin` folder added to `PATH`.
- **Windows:** the `kotlin-compiler-<version>.zip` archive from the Kotlin releases on GitHub, with
  its `bin` folder added to `PATH`, or `scoop install kotlin`. PowerShell finds `kotlinc.bat` and
  `kotlinc.cmd` there.

## Commands

| Command | What it does |
| ------- | ------------ |
| Kotlin: Run File | Saves the current file, compiles it with `kotlinc <file> -include-runtime -d <jar>` into a jar in the system temporary folder, and runs `java -jar <jar>` in the terminal, from the file's folder. |
| Kotlin: Run Script | Saves the current file and runs `kotlinc -script <file>` in the terminal, from the file's folder. |

**Where they appear.** Run File is available for `.kt` files. It has a button on the plugin
toolbar, the key binding `ctrl+alt+n` in `.kt` documents, and an entry in the file, tab and editor
menus. Run Script is available for `.kts` files, with its own plugin toolbar button, `ctrl+alt+n`
in `.kts` documents and the same menus. The Run Script button also appears in Gradle build scripts
such as `build.gradle.kts`, which are not meant to run as scripts.

**Temporary jar.** The jar is named after the file, for example `Main.jar` for `Main.kt`, in the
`winc-kotlin` folder of the system temporary folder (`$TMPDIR` or `/tmp`, `%TEMP%` on Windows). It
is replaced on every run.

**Problems.** In the terminal output, compiler messages such as
`Main.kt:3:13: error: unresolved reference 'missing'.` and stack trace lines such as
`at MainKt.main(Main.kt:4)` become links. Hold ⌘ (Ctrl on Windows and Linux) and click to open the
file at that line.

## Known limits

- Run File compiles only the current file. A file that uses declarations from other files fails to
  compile. Use the Gradle plugin for projects.
- The file needs a `main` function. `kotlinc` then writes it as the jar's main class.
- Compiling with `kotlinc` takes several seconds, because it starts a new JVM every time.
- Run Script is also offered for Gradle build scripts such as `build.gradle.kts`, which cannot run
  as plain scripts.
- Stack trace links work for files in the folder of the current file.
- In a remote project the commands run on the remote host, which needs the JDK and `kotlinc`
  installed.
