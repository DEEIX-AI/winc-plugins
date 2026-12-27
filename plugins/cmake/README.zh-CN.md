# CMake

[English](README.md) · 简体中文

在 Winc 中配置、构建、测试、安装并运行 CMake 项目。GCC、Clang 与 MSVC 输出的构建错误与警告会作为诊断显示
在编辑器中。

## 所需程序

本插件启动 `cmake` 与随其一同提供的 `ctest`，并在「运行可执行文件」与列出预设时启动 `sh`（macOS 与
Linux）或 `powershell`（Windows）。CMake 还需要生成器所对应的构建工具，以及 C 或 C++ 编译器。

| 系统    | 安装 CMake 与构建工具 |
| ------- | --------------------- |
| macOS   | 执行 `brew install cmake`，或使用 cmake.org 提供的安装程序。`xcode-select --install` 提供 `make` 与 Clang。如需 Ninja，请执行 `brew install ninja` |
| Linux   | Debian 与 Ubuntu：执行 `sudo apt install cmake build-essential`，如需 Ninja 再执行 `sudo apt install ninja-build`。Fedora：执行 `sudo dnf install cmake gcc gcc-c++ make`，如需 Ninja 再执行 `sudo dnf install ninja-build` |
| Windows | 执行 `winget install Kitware.CMake`，或使用 cmake.org 提供的安装程序。已安装 Visual Studio 及其 C++ 工作负载时，默认生成器使用 Visual Studio。否则请安装 MinGW-w64 GCC 或 LLVM Clang 等编译器，执行 `winget install Ninja-build.Ninja` 安装 Ninja，并在设置中选择 Ninja |

这些程序须位于 Winc 所见的 `PATH` 中。在 macOS 上，Winc 启动之后安装的程序须重新启动 Winc 才能找到。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| CMake：配置 | 保存全部文件，在终端中按设置中的生成器与构建类型执行 `cmake -S . -B <构建目录>`。 |
| CMake：按预设配置 | 询问配置预设，保存全部文件，在终端中执行 `cmake --preset=<名称>`。 |
| CMake：构建 | 保存全部文件，在后台执行 `cmake --build <构建目录> --config <构建类型>`。 |
| CMake：构建目标 | 询问目标，在后台只构建该目标。 |
| CMake：按预设构建 | 询问构建预设，保存全部文件，在后台执行 `cmake --build --preset=<名称>`。 |
| CMake：清理 | 在后台构建 `clean` 目标，删除构建产物。 |
| CMake：运行测试 | 在终端中执行 `ctest --test-dir <构建目录> -C <构建类型> --output-on-failure`。 |
| CMake：安装 | 在终端中执行 `cmake --install <构建目录> --config <构建类型>`。 |
| CMake：运行可执行文件 | 询问已构建的程序，在终端中于程序所在目录运行该程序，程序可以读取输入。 |

「配置」与「按预设配置」还会传入 `-DCMAKE_EXPORT_COMPILE_COMMANDS=ON`，使 CMake 在构建目录中写入
`compile_commands.json`。clangd 等语言服务器读取该文件，以获知每个文件的包含路径与编译选项。构建目录为
`build` 时，clangd 会自动找到该文件。

**可用范围。** 项目目录中含有 `CMakeLists.txt` 时，这些命令可用。「按预设配置」与「按预设构建」则要求存在
`CMakePresets.json` 或 `CMakeUserPresets.json`。「配置」「构建」「清理」「运行测试」与「运行可执行文件」位于
文件树的目录右键菜单中。在 `CMakeLists.txt` 与 `.cmake` 文件中，插件栏上有「配置」「构建」与「运行测试」按钮。
在 CMake 项目的 C 与 C++ 文件中，插件栏上有「构建」按钮。

**记住的值。** 目标、预设名称与可执行文件在首次运行时询问，并按项目记住。选择命令时按住 ⌥（Windows 与
Linux 上为 Alt）即可修改。预设菜单列出项目中可在当前系统上使用的预设，「自动」表示名为 `default` 的预设。

**问题。** 「构建」「构建目标」与「按预设构建」将编译器信息作为诊断显示在相应文件中，包括 GCC 与 Clang 的
`main.c:4:18: error: message` 形式，以及 MSVC 的 `main.cpp(4,18): error C2065: message` 形式。构建期间重新
运行配置步骤时输出的 `CMake Error at CMakeLists.txt:8 (add_executable):` 这类信息显示在相应行上，具体说明位于
输出的后续各行，可在失败通知中查看。再次运行时替换上一次的结果。在「配置」「运行测试」与「运行可执行文件」的
终端输出中，上述位置、形如 `test.cpp:12: Failure` 的测试失败行以及断言信息会成为链接。按住 ⌘（Windows 与
Linux 上为 Ctrl）点击即可打开文件并跳转到该行。

## 设置

| 设置 | 取值 | 默认值 |
| ---- | ---- | ------ |
| 生成器 | CMake 默认、Ninja、Unix Makefiles | CMake 默认 |
| 构建目录 | 相对于项目目录的路径，或绝对路径 | `build` |
| 构建类型 | 调试、发布、发布（含调试信息）、发布（最小体积） | 调试 |
| 使用预设 | 开、关 | 关 |

生成器只在「配置」创建新的构建目录时使用。CMake 不允许更改已有构建目录的生成器，因此改用其他生成器之前，
请先删除构建目录。构建类型在配置时作为 `CMAKE_BUILD_TYPE` 传入，在构建、测试与安装时作为配置名称传入，
因此 Visual Studio 等多配置生成器构建的也是同一类型。

## 预设

「按预设配置」与「按预设构建」使用项目中的预设，以及预设所指定的工具链文件、生成器与构建目录。「按预设构建」使用
`buildPresets` 中的预设。

「配置」与「构建」（包括插件栏与目录右键菜单中的）默认不读取预设，因此在交叉编译项目中会使用本机的编译器。
开启「使用预设」后，它们改为执行「按预设配置」与「按预设构建」，此时在没有预设文件的项目中不可用。

其他命令使用「构建目录」设置，因此如需对某个预设运行「清理」「运行测试」或「安装」，请将「构建目录」设为
该预设的 `binaryDir`。

## 并行构建

使用 Ninja 时，构建会用到全部处理器核心。使用 Makefile 生成器时，除非设置了环境变量
`CMAKE_BUILD_PARALLEL_LEVEL`，CMake 每次只运行一个任务。在 macOS 与 Linux 上，Winc 运行命令前会加载您的
shell 配置，因此在其中加入 `export CMAKE_BUILD_PARALLEL_LEVEL=8` 这样的一行即可作用于本插件的构建。
在 Windows 上，请将其设为用户环境变量。

## 已知限制

- 设置对全部项目生效。需要其他构建目录或构建类型的项目，须在处理该项目时修改设置。
- 「运行可执行文件」不向程序传递参数。
- 只含文件名的断言信息，例如 macOS C 库输出的 `file unit.c, line 3`，只有在该文件直接位于项目目录中时才会
  成为链接。
- 「安装」写入项目的安装前缀。未设置 `CMAKE_INSTALL_PREFIX` 时，macOS 与 Linux 上为 `/usr/local`，可能需要
  管理员权限。
- 使用 Visual Studio 生成器时，命令使用 Winc 启动时的环境。Ninja 与 MSVC `cl` 搭配使用时需要 Visual Studio
  开发者环境，此时请从 Developer PowerShell 启动 Winc。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 CMake。
