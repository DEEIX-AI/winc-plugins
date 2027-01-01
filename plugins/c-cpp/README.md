# C & C++

English · [简体中文](README.zh-CN.md)

Compile, run, check and debug single C and C++ files with GCC or Clang, show compiler errors and
warnings in the editor, and insert common C and C++ snippets.

CMake and Makefile projects are covered by the separate CMake and Make plugins.

## Requirements

The plugin starts `sh` (macOS and Linux) or `powershell` (Windows), which start the compiler
chosen in the settings: `cc`, `gcc` or `clang` for C, `c++`, `g++` or `clang++` for C++. Only the
compiler you choose has to be installed.

| Platform | Install a compiler                                                                    |
| -------- | ------------------------------------------------------------------------------------- |
| macOS    | `xcode-select --install`. This provides `cc`, `c++`, `clang` and `clang++`. On macOS `gcc` and `g++` are also Apple Clang. For GNU GCC install `brew install gcc`, which provides `gcc-16` and similar names, not `gcc` |
| Linux    | Debian and Ubuntu: `sudo apt install build-essential`, and `sudo apt install clang` for Clang. Fedora: `sudo dnf install gcc gcc-c++ clang`, plus `libasan libubsan` for Run File with Sanitizers |
| Windows  | MinGW-w64 GCC (for example through MSYS2: `pacman -S mingw-w64-ucrt-x86_64-gcc`) or LLVM Clang (`winget install LLVM.LLVM`). Add the `bin` folder to `PATH`. MSVC `cl` is not used and not required. MinGW and Clang usually do not provide `cc` and `c++`, so choose `gcc` and `g++` or `clang` and `clang++` in the settings |

The compiler must be on the `PATH` that Winc sees. On macOS, programs installed after Winc started
are found after Winc restarts.

## Commands

| Command                  | Where                                                     | What it does |
| ------------------------ | --------------------------------------------------------- | ------------ |
| Run File                 | Toolbar button, `ctrl+alt+n`, file, tab and editor menus  | Saves the file, compiles it into the system temporary folder (`$TMPDIR/winc-c-cpp/<name>` or `%TEMP%\winc-c-cpp\<name>.exe`) and runs it in the terminal, where you can type input. The program runs in the folder of the source file |
| Run File with Arguments  | File, tab and editor menus                                | Like Run File, and passes the program arguments you enter. Tick "Remember these values for this project" to skip the question next time, and hold ⌥ (Alt on Windows and Linux) when choosing the command to change them |
| Run File with Sanitizers | Toolbar button, file, tab and editor menus (macOS and Linux) | Compiles with `-g -O1 -fno-omit-frame-pointer -fsanitize=address,undefined` and runs the program. Memory errors, leaks on Linux and undefined behavior stop the program with a report, and the source locations in the report are links |
| Compile File             | File, tab and editor menus                                | Saves the file and compiles it in the background into an executable next to the source (`<name>`, or `<name>.exe` on Windows). Errors, warnings and notes appear in the editor |
| Check File               | Toolbar button, file, tab and editor menus                | Checks the file with `-fsyntax-only` in the background, without linking, so files without `main` work too. Errors, warnings and notes appear in the editor |

`.c` files use the C compiler and the C standard. `.cpp`, `.cc`, `.cxx` and `.c++` files use the C++
compiler and the C++ standard. Every command passes the warning flags and the extra flags from the
settings.

**Problems.** The commands read the GCC and Clang format `file:line:column: error: message`, with
warnings, notes (shown as information) and the warning option in brackets as the code.
UndefinedBehaviorSanitizer reports `file:line:column: runtime error: ...` and AddressSanitizer stack
frames such as `#0 0x4f5c in main /src/a.c:3:5` are recognized too. Background commands show the
problems in the editor. In the terminal, hold ⌘ (Ctrl on Windows and Linux) and click a location to
open it.

## Settings

| Setting       | Values                                             | Default |
| ------------- | -------------------------------------------------- | ------- |
| C compiler    | `cc`, `gcc`, `clang`                               | `cc`    |
| C++ compiler  | `c++`, `g++`, `clang++`                            | `c++`   |
| C standard    | C99, C11, C17, C23                                 | C17     |
| C++ standard  | C++11, C++14, C++17, C++20, C++23                  | C++17   |
| Optimization  | `-O0`, `-O2`, `-g`                                 | `-O0`   |
| Warnings      | `-Wall`, `-Wall -Wextra`, `-Wall -Wextra -Wpedantic` | `-Wall` |
| Extra flags   | Any options separated by spaces, such as `-lm -I include` | empty |
| Check on save | On or off. Runs Check File after each save of a C or C++ file | Off |

C23 needs GCC 14 or Clang 18. C++20 needs GCC 10 or Clang 10. C++23 needs GCC 11 or Clang 17.

## Snippets

34 C snippets and 40 C++ snippets. Type the prefix and pick the snippet from the completion list,
or use Insert Snippet in the command palette.

| Prefixes | C | C++ |
| -------- | - | --- |
| Program structure | `main`, `maina`, `program`, `fn`, `sfn`, `inc`, `incq`, `guard`, `once`, `def`, `ifdef`, `externc` | `main`, `maina`, `program`, `fastio`, `fn`, `inc`, `incq`, `guard`, `once`, `def`, `ifdef`, `externc`, `ns` |
| Types | `struct`, `tstruct`, `node`, `enum`, `tenum` | `class`, `class5`, `iface`, `struct`, `enumc`, `tfn`, `tclass`, `ostream` |
| Control flow | `for`, `forr`, `fora`, `switch`, `do` | `for`, `forr`, `fore`, `formap`, `switch`, `do`, `try`, `lambda` |
| Memory and containers | `malloc`, `calloc`, `realloc`, `arrlen` | `uptr`, `sptr`, `vec`, `umap`, `all`, `sort` |
| Input and output | `fopen`, `readlines`, `printf`, `eprintf`, `scanf`, `dbg` | `cout`, `dbg`, `ifstream`, `ofstream` |
| Other | `cmp`, `clock` | `chrono` |

## Language server and debugger

Language servers and debugging are off by default. When they are on, Winc uses this plugin for them
even while the plugin itself is off, and installs the plugin when it is needed.

**Language server.** Winc starts `clangd` for C and C++ files.

**Debugger.** Winc starts `lldb-dap` and debugs a built program with the configurations of type
`lldb` in `.winc/run.json`. Winc can generate one from the current file. Winc
0.4.408 or later opens a terminal tab for the output and the input of the program. Windows needs
LLDB 23 or newer for this.

Winc shows the install command when a program is missing. A command of your own in the Winc settings
comes first.

## Known limits

- Only one source file is compiled. Programs split over several files need a build system, such as
  the CMake or Make plugin.
- Extra flags and program arguments are split at spaces. Quotes and shell syntax are not
  interpreted, so an argument cannot contain a space.
- Compile File links the program, so a file without `main` reports a link error. Use Check File for
  such files. Linker errors have no line and appear only in the failure notification.
- Run File with Sanitizers is not available on Windows, where MinGW GCC has no AddressSanitizer.
  LeakSanitizer is part of AddressSanitizer on Linux but not with Apple Clang on macOS.
- On macOS, AddressSanitizer stack frames name the file without its folder, so the link works only
  when the file is in the folder of the program.
- Run File uses one temporary executable per file name. Running two files with the same name at
  the same time from different folders replaces the first executable.
