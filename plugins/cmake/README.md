# CMake

English · [简体中文](README.zh-CN.md)

Configure, build, test, install and run CMake projects from Winc. Build errors and warnings from
GCC, Clang and MSVC appear as diagnostics in the editor.

## Requirements

The plugin starts `cmake` and `ctest`, which come together, and `sh` (macOS and Linux) or
`powershell` (Windows) for Run Executable and to list the presets. CMake also needs a build tool for its generator and a
C or C++ compiler.

| Platform | Install CMake and a build tool |
| -------- | ------------------------------ |
| macOS    | `brew install cmake`, or the installer from cmake.org. `xcode-select --install` provides `make` and Clang. For Ninja, `brew install ninja` |
| Linux    | Debian and Ubuntu: `sudo apt install cmake build-essential`, and `sudo apt install ninja-build` for Ninja. Fedora: `sudo dnf install cmake gcc gcc-c++ make`, and `sudo dnf install ninja-build` for Ninja |
| Windows  | `winget install Kitware.CMake`, or the installer from cmake.org. With Visual Studio and its C++ workload installed, the default generator uses it. Otherwise install a compiler such as MinGW-w64 GCC or LLVM Clang, install Ninja with `winget install Ninja-build.Ninja`, and choose Ninja in the settings |

The programs must be on the `PATH` that Winc sees. On macOS, programs installed after Winc started
are found after Winc restarts.

## Commands

| Command | What it does |
| ------- | ------------ |
| CMake: Configure | Saves all files and runs `cmake -S . -B <build folder>` in the terminal, with the generator and build type from the settings. |
| CMake: Configure Preset | Asks for a configure preset, saves all files and runs `cmake --preset=<name>` in the terminal. |
| CMake: Build | Saves all files and runs `cmake --build <build folder> --config <build type>` in the background. |
| CMake: Build Target | Asks for a target and builds only that target in the background. |
| CMake: Build Preset | Asks for a build preset, saves all files and runs `cmake --build --preset=<name>` in the background. |
| CMake: Clean | Builds the `clean` target in the background, which deletes the build outputs. |
| CMake: Run Tests | Runs `ctest --test-dir <build folder> -C <build type> --output-on-failure` in the terminal. |
| CMake: Install | Runs `cmake --install <build folder> --config <build type>` in the terminal. |
| CMake: Run Executable | Asks for a built program and runs it in the terminal, in the program's own folder, where it can read input. |

Configure and Configure Preset also pass `-DCMAKE_EXPORT_COMPILE_COMMANDS=ON`, so CMake writes
`compile_commands.json` into the build folder. Language servers such as clangd read it to know the
include paths and flags of each file. clangd finds it on its own when the build folder is `build`.

**Where they appear.** The commands are available when the project folder contains
`CMakeLists.txt`. Configure Preset and Build Preset need `CMakePresets.json` or
`CMakeUserPresets.json` instead. Configure, Build, Clean, Run Tests and Run Executable are in the
folder menu of the file tree. In `CMakeLists.txt` and `.cmake` files, the plugin toolbar shows
Configure, Build and Run Tests. In C and C++ files of a CMake project it shows Build.

**Remembered values.** The target, the preset names and the executable are asked for the first
time and remembered for the project. Hold ⌥ (Alt on Windows and Linux) while choosing the command
to change them. The preset menus list the presets of the project that CMake can use on this
system. Auto is the preset named `default`.

**Problems.** Build, Build Target and Build Preset show compiler messages as diagnostics in the
files: the GCC and Clang form `main.c:4:18: error: message` and the MSVC form
`main.cpp(4,18): error C2065: message`. Messages such as `CMake Error at CMakeLists.txt:8
(add_executable):` from a configure step that runs during the build appear at that line. The
explanation follows on the next lines of the output, in the failure notification. A new run
replaces the previous results. In the terminal output of Configure, Run Tests and Run Executable,
the same locations, test failures such as `test.cpp:12: Failure` and assertion messages become
links. Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that line.

## Settings

| Setting | Values | Default |
| ------- | ------ | ------- |
| Generator | CMake default, Ninja, Unix Makefiles | CMake default |
| Build folder | A path relative to the project folder, or an absolute path | `build` |
| Build type | Debug, Release, Release with debug info, Minimum size release | Debug |
| Use presets | On, Off | Off |

The generator is used only when Configure creates a new build folder. CMake refuses to switch the
generator of an existing build folder, so delete the folder before configuring with another
generator. The build type is passed as `CMAKE_BUILD_TYPE` when configuring and as the
configuration when building, testing and installing, so multi-configuration generators such as
Visual Studio build the same type.

## Presets

Configure Preset and Build Preset use the presets of the project, with the toolchain file, generator
and build folder that a preset sets. Build Preset uses the presets in `buildPresets`.

Configure and Build, also on the toolbar and in the folder menu, do not read presets by default. In a
project that cross-compiles they then use the compiler of your own system. Turn on Use presets to
make them run Configure Preset and Build Preset instead. While it is on, they are not available in
projects without a presets file.

The other commands use the Build folder setting, so to run
Clean, Run Tests or Install for a preset, set Build folder to the preset's `binaryDir`.

## Parallel builds

With Ninja, builds use all processor cores. With Makefile generators, CMake runs one job at a time
unless the environment variable `CMAKE_BUILD_PARALLEL_LEVEL` is set. Winc loads your shell
configuration before it runs commands on macOS and Linux, so a line such as
`export CMAKE_BUILD_PARALLEL_LEVEL=8` in it applies to the plugin's builds. On Windows, set it as a
user environment variable.

## Known limits

- The settings apply to all projects. A project that needs another build folder or build type
  needs the setting changed while working on it.
- Run Executable passes no arguments to the program.
- Assertion messages that name only a file name, such as `file unit.c, line 3` from the macOS C
  library, become links only when that file is at the top of the project folder.
- Install writes to the install prefix of the project, `/usr/local` on macOS and Linux unless
  `CMAKE_INSTALL_PREFIX` is set, which may need administrator rights.
- With Visual Studio generators the commands use the environment Winc was started with. Ninja
  with MSVC `cl` needs the Visual Studio developer environment, so start Winc from a Developer
  PowerShell for that combination.
- In a remote project the commands run on the remote host, which needs CMake installed.
