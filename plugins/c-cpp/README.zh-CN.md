# C & C++

[English](README.md) · 简体中文

使用 GCC 或 Clang 编译、运行、检查和调试单个 C 与 C++ 文件，在编辑器中显示编译错误与警告，并提供常用的
C 与 C++ 代码片段。

CMake 与 Makefile 项目由单独的 CMake 插件和 Make 插件提供支持。

## 所需软件

插件在 macOS 与 Linux 上启动 `sh`，在 Windows 上启动 `powershell`，再由它们启动设置中选择的编译器：C 为
`cc`、`gcc` 或 `clang`，C++ 为 `c++`、`g++` 或 `clang++`。只需安装所选的编译器。

| 系统    | 安装编译器 |
| ------- | ---------- |
| macOS   | 运行 `xcode-select --install`，提供 `cc`、`c++`、`clang` 与 `clang++`。macOS 上的 `gcc` 与 `g++` 同样是 Apple Clang。需要 GNU GCC 时运行 `brew install gcc`，它提供的是 `gcc-16` 等名称，而非 `gcc` |
| Linux   | Debian 与 Ubuntu：`sudo apt install build-essential`，Clang 另需 `sudo apt install clang`。Fedora：`sudo dnf install gcc gcc-c++ clang`，「带检测器运行文件」另需 `libasan libubsan` |
| Windows | MinGW-w64 GCC（例如通过 MSYS2 运行 `pacman -S mingw-w64-ucrt-x86_64-gcc`）或 LLVM Clang（`winget install LLVM.LLVM`），并把其 `bin` 目录加入 `PATH`。插件不使用也不需要 MSVC 的 `cl`。MinGW 与 Clang 通常不提供 `cc` 与 `c++`，请在设置中选择 `gcc` 与 `g++`，或 `clang` 与 `clang++` |

编译器须位于 Winc 所见的 `PATH` 中。在 macOS 上，Winc 启动之后安装的程序须重新启动 Winc 才能找到。

## 命令

| 命令             | 位置                                         | 作用 |
| ---------------- | -------------------------------------------- | ---- |
| 运行文件         | 插件栏按钮、`ctrl+alt+n`、文件、标签与编辑区菜单 | 保存文件，编译到系统临时目录（`$TMPDIR/winc-c-cpp/<名称>` 或 `%TEMP%\winc-c-cpp\<名称>.exe`），然后在终端中运行，可以在终端中输入。程序的工作目录为源文件所在目录 |
| 带参数运行文件   | 文件、标签与编辑区菜单                       | 与「运行文件」相同，并把填写的参数传给程序。勾选「为此项目记住这些值」后不再询问，按住 ⌥（Windows 与 Linux 上为 Alt）选择命令即可修改 |
| 带检测器运行文件 | 插件栏按钮、文件、标签与编辑区菜单（macOS 与 Linux） | 以 `-g -O1 -fno-omit-frame-pointer -fsanitize=address,undefined` 编译并运行程序。内存错误、Linux 上的内存泄漏以及未定义行为会使程序停止并输出报告，报告中的源码位置可以点击 |
| 编译文件         | 文件、标签与编辑区菜单                       | 保存文件，在后台编译为源文件旁的可执行文件（`<名称>`，Windows 上为 `<名称>.exe`）。错误、警告与说明显示在编辑器中 |
| 检查文件         | 插件栏按钮、文件、标签与编辑区菜单           | 在后台以 `-fsyntax-only` 检查文件，不进行链接，因此没有 `main` 的文件同样适用。错误、警告与说明显示在编辑器中 |

`.c` 文件使用 C 编译器与 C 标准，`.cpp`、`.cc`、`.cxx` 与 `.c++` 文件使用 C++ 编译器与 C++ 标准。每条命令都传入设置中的警告选项与附加选项。

**问题。** 命令按 GCC 与 Clang 的 `文件:行:列: error: 说明` 格式识别问题，包括警告、说明（显示为信息），并以方括号中的警告选项作为问题代码。UndefinedBehaviorSanitizer 的 `文件:行:列: runtime error: ...` 与 AddressSanitizer 的栈帧（例如 `#0 0x4f5c in main /src/a.c:3:5`）同样可以识别。后台命令把问题显示在编辑器中。在终端中按住 ⌘（Windows 与 Linux 上为 Ctrl）点击位置即可打开。

## 设置

| 设置       | 可选值                                             | 默认值 |
| ---------- | -------------------------------------------------- | ------ |
| C 编译器   | `cc`、`gcc`、`clang`                               | `cc`   |
| C++ 编译器 | `c++`、`g++`、`clang++`                            | `c++`  |
| C 标准     | C99、C11、C17、C23                                 | C17    |
| C++ 标准   | C++11、C++14、C++17、C++20、C++23                  | C++17  |
| 优化       | `-O0`、`-O2`、`-g`                                 | `-O0`  |
| 警告       | `-Wall`、`-Wall -Wextra`、`-Wall -Wextra -Wpedantic` | `-Wall` |
| 附加选项   | 以空格分隔的任意选项，例如 `-lm -I include`        | 空     |
| 保存时检查 | 开或关。每次保存 C 或 C++ 文件后运行「检查文件」   | 关     |

C23 需要 GCC 14 或 Clang 18。C++20 需要 GCC 10 或 Clang 10。C++23 需要 GCC 11 或 Clang 17。

## 代码片段

提供 34 个 C 片段与 40 个 C++ 片段。输入前缀后从补全列表中选择，或在命令面板中使用「插入代码片段」。前缀见上文英文部分的表格。

## 语言服务器与调试器

语言服务器与调试默认关闭。开启后，即使本插件处于关闭状态，Winc 也会使用其中的声明，并在需要时自动安装本插件。

**语言服务器。** 为 C 与 C++ 文件启动 `clangd`。

**调试器。** 启动 `lldb-dap`，按 `.winc/run.json` 中类型为 `lldb` 的配置调试编译好的程序。Winc 可按当前文件生成
一个配置。Winc 0.4.408 或更高版本会打开一个终端标签页，
显示程序的输出并接收输入，Windows 上还需要 LLDB 23 或更新版本。

缺少程序时，Winc 会显示安装命令。Winc 设置中自行填写的命令优先。

## 已知限制

- 只编译一个源文件。由多个文件组成的程序需要构建系统，例如 CMake 插件或 Make 插件。
- 附加选项与程序参数按空格拆分，不解析引号与 shell 语法，因此单个参数不能包含空格。
- 「编译文件」会链接程序，因此没有 `main` 的文件会报告链接错误，这类文件请使用「检查文件」。链接错误没有行号，只显示在失败通知中。
- Windows 上不提供「带检测器运行文件」，因为 MinGW GCC 不支持 AddressSanitizer。LeakSanitizer 在 Linux 上包含于 AddressSanitizer 中，macOS 上的 Apple Clang 不支持。
- 在 macOS 上，AddressSanitizer 栈帧中的文件名不含目录，只有文件位于程序所在目录时链接才有效。
- 「运行文件」按文件名使用同一个临时可执行文件。同时运行不同目录中同名的两个文件时，后者会替换前者的可执行文件。
