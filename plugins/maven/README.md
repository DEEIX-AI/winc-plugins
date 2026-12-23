# Maven

English · [简体中文](README.zh-CN.md)

Build, test and package Maven projects. The commands use the project's Maven Wrapper when it has
one, and `mvn` otherwise. For running and checking single Java files, install the Java plugin as
well.

## Requirements

The plugin starts these programs:

| Program      | Platform        | Used for     |
| ------------ | --------------- | ------------ |
| `sh`         | macOS and Linux | All commands |
| `powershell` | Windows         | All commands |

The script runs `./mvnw` (`mvnw.cmd` on Windows) when the Maven project folder contains it and the
Use Maven Wrapper setting is on, and `mvn` otherwise. Maven needs a JDK, see the Java plugin for how to
install one. A project with a Maven Wrapper needs no Maven installation, but the wrapper downloads
Maven on its first run. Install Maven for projects without a wrapper:

- **macOS:** `brew install maven`.
- **Linux:** the distribution package, for example `sudo apt install maven` or
  `sudo dnf install maven`, or the archive from maven.apache.org.
- **Windows:** `scoop install maven` or `choco install maven`, or the archive from maven.apache.org
  with its `bin` folder added to `PATH`.

## Commands

| Command | Runs | Where |
| ------- | ---- | ----- |
| Maven: Compile | `mvn compile` | Background |
| Maven: Test | `mvn test` | Terminal |
| Maven: Package | `mvn package` | Background |
| Maven: Install | `mvn install` | Terminal |
| Maven: Clean | `mvn clean` | Terminal |
| Maven: Verify | `mvn verify` | Background |
| Maven: Run Goal | `mvn <goals>`, with goals you type | Terminal |
| Maven: Test Current Class | `mvn test -Dtest=<class> -Dsurefire.failIfNoSpecifiedTests=false` | Terminal |
| Maven: Dependency Tree | `mvn dependency:tree` | Terminal |

All commands save all files first and run in the Maven project folder of the current file or of
the folder chosen in the file tree. That is the nearest folder above it with a `pom.xml`. When the
folder above that also has a `pom.xml`, as in a project with modules, the command runs in the
topmost one, but never above the opened folder. The options from the settings come before the
goals, for example `./mvnw -B -ntp compile`.

**Where they appear.** The commands are available when the opened folder, or a folder one or two
levels below it, contains `pom.xml`. All
except Test Current Class are in the folder menu of the file tree. Test Current Class is in the
file, tab and editor menus of `.java` files. It accepts only files under a `src/test` folder and
names the class by the file name. In a Maven project, `pom.xml` and the other XML, Java, Kotlin,
Scala and Groovy files show three plugin toolbar buttons: Compile with Maven, Run Maven Tests and
Run Maven Goal.

**Run Goal.** Type goals, phases and options separated by spaces, for example
`clean install -DskipTests`. Quotes are not interpreted, so a single option cannot contain spaces.
The goals are remembered for the project. Hold ⌥ (Alt on Windows and Linux) while choosing the
command to type other goals.

**Problems.** Compile, Package and Verify show compiler messages such as
`[ERROR] /home/me/app/src/main/java/App.java:[12,5] cannot find symbol` and
`[WARNING] …/App.java:[7,13] [removal] …` as diagnostics in the files. A new run replaces the
previous results. A failed run shows a notification with the end of the output. In the terminal
output of the other commands these messages become links. Hold ⌘ (Ctrl on Windows and Linux) and
click to open the file at that line.

## Settings

| Setting | Default | Effect |
| ------- | ------- | ------ |
| Use Maven Wrapper | On | Run `mvnw` from the Maven project folder when it exists. When off, always run `mvn`. |
| Offline | Off | Pass `-o`, so Maven uses only the local repository and downloads nothing. |
| Batch mode | On | Pass `-B` and `-ntp`, which turn off colors, prompts and download progress. |

## Known limits

- Commands show only when `pom.xml` is at most two folders below the opened folder. They need an
  open file or a folder chosen in the file tree, so the command palette cannot run them without an
  open file.
- Test Current Class runs from the topmost project folder, so in a project with modules every module
  runs its test phase. Classes with the same name in different packages all run.
- Kotlin compiler messages are not turned into diagnostics.
- Maven prints compiler errors twice, so each error can appear twice in the editor.
- In a remote project the commands run on the remote host, which needs a JDK and Maven or a wrapper.
