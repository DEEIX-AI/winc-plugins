# Fortran

[English](README.md) · 简体中文

使用 gfortran 编译并运行单个 Fortran 文件，在编辑器中显示编译错误与警告，并构建、运行与测试使用 Fortran
包管理器（fpm）的项目。

## 所需程序

本插件启动 `gfortran` 与 `fpm`，「编译并运行文件」在 macOS 与 Linux 上还启动 `sh`，在 Windows 上启动
`powershell`。只有 fpm 命令需要 fpm。

| 系统    | 安装 gfortran | 安装 fpm |
| ------- | ------------- | -------- |
| macOS   | 执行 `brew install gcc`，其中提供 `gfortran` | 执行 `brew tap fortran-lang/fortran`，然后执行 `brew install fpm` |
| Linux   | Debian 与 Ubuntu：执行 `sudo apt install gfortran`。Fedora：执行 `sudo dnf install gcc-gfortran` | 执行 `conda install -c conda-forge fpm`，或使用 GitHub 上 fpm 发布页面提供的可执行文件 |
| Windows | MinGW-w64 gfortran，例如通过 MSYS2 执行 `pacman -S mingw-w64-ucrt-x86_64-gcc-fortran`，并把其 `bin` 目录加入 `PATH` | MSYS2：执行 `pacman -S mingw-w64-ucrt-x86_64-fpm`，或执行 `conda install -c conda-forge fpm` |

「仅编译」使用 `-fdiagnostics-plain-output`，需要 GCC 11 及以上版本。`gfortran` 与 `fpm` 须位于 Winc 所见的
`PATH` 中。在 macOS 上，Winc 启动之后安装的程序须重新启动 Winc 才能找到。

## 命令

| 命令 | 位置 | 显示条件 | 作用 |
| ---- | ---- | -------- | ---- |
| Fortran：编译并运行文件 | 插件栏按钮、文件、标签与编辑区菜单 | Fortran 文件 | 保存文件，使用 `gfortran -Wall -g` 编译到系统临时目录（`$TMPDIR/winc-fortran/<名称>` 或 `%TEMP%\winc-fortran\<名称>.exe`），然后在终端中运行，可以在终端中输入。程序的工作目录为源文件所在目录。模块文件（`.mod`）写入同一临时目录 |
| Fortran：仅编译 | 文件、标签与编辑区菜单 | Fortran 文件 | 保存文件，在后台执行 `gfortran -fdiagnostics-plain-output -Wall -c`，在源文件旁生成 `<名称>.o` 及可能的 `.mod` 文件。错误与警告显示在编辑器中 |
| Fortran：fpm 构建 | Fortran 文件的插件栏按钮、目录菜单 | 项目含有 `fpm.toml` | 在后台执行 `fpm build`，编译错误显示在编辑器中 |
| Fortran：fpm 运行 | 目录菜单 | 项目含有 `fpm.toml` | 在终端中执行 `fpm run` |
| Fortran：fpm 测试 | Fortran 文件的插件栏按钮、目录菜单 | 项目含有 `fpm.toml` | 在终端中执行 `fpm test` |

Fortran 文件指以 `.f90`、`.f95`、`.f03`、`.f08`（自由格式）以及 `.f`、`.for`、`.ftn`、`.fpp`（固定格式）结尾
的文件，不区分大小写。gfortran 根据扩展名选择源码格式，并对 `.F90` 等大写扩展名先运行预处理器。fpm 命令均在
项目目录中运行，并先保存全部文件。

「编译并运行文件」在 Fortran 文档中的快捷键为 `ctrl+alt+n`。Winc 将 `.ftn` 与 `.fpp` 文件
作为纯文本打开，该快捷键在其中不可用。

**问题。** 「仅编译」将形如 `main.f90:5:7: Error: Symbol 'y' at (1) has no IMPLICIT type` 的信息连同级别作为
诊断显示。「fpm 构建」将 gfortran 输出的位置行（例如 `src/demo.f90:7:12:`）作为错误显示在相应行上，说明位于
其后的输出与失败通知中。再次运行时替换上一次的结果。在其他命令的终端输出中，编译器位置、形如
`At line 4 of file main.f90` 的运行时错误以及调用栈行会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可
打开文件并跳转到该行。

## 已知限制

- 「编译并运行文件」只编译当前文件。使用其他文件中模块的程序需要 fpm 或其他构建系统。
- 「编译并运行文件」按文件名使用同一个临时可执行文件。同时运行不同目录中同名的两个文件时，后者会替换前者的
  可执行文件。
- 「fpm 构建」使用 fpm 的编译选项，每条信息分多行输出，并在第一个错误处停止。因此其诊断总是错误，文字为
  位置行。
- 项目中有多个可执行文件时，「fpm 运行」只列出它们而不运行。请在终端中执行 `fpm run <名称>` 运行所需的程序。
- 项目目录中须含有 `fpm.toml`。不识别子目录中的 fpm 项目。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 gfortran 与 fpm。
