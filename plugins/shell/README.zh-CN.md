# Shell Scripts

[English](README.md) · 简体中文

在 Winc 中运行 sh、bash、zsh 与 PowerShell 脚本，并使用 ShellCheck 检查 shell 脚本。

## 所需程序

本插件会启动以下程序：

| 程序         | 系统            | 用途                                     |
| ------------ | --------------- | ---------------------------------------- |
| `sh`         | macOS 与 Linux  | 运行文件，并由其启动脚本的解释器         |
| `bash`、`zsh`、`ksh`、`env` | macOS 与 Linux | 「运行文件」为脚本启动的解释器 |
| `pwsh`       | macOS 与 Linux  | 运行 `.ps1` 脚本                         |
| `powershell` | Windows         | 运行 `.ps1` 脚本                         |
| `shellcheck` | 全部            | 使用 ShellCheck 检查                     |

`sh` 与 Windows PowerShell 随系统提供。macOS 与大多数 Linux 发行版自带 bash 与 zsh。其他程序仅在使用时安装：

- 「使用 ShellCheck 检查」须安装 **ShellCheck**。在 macOS 上执行 `brew install shellcheck`。在 Linux 上使用
  发行版的软件包，例如执行 `sudo apt install shellcheck` 或 `sudo dnf install ShellCheck`。在 Windows 上执行
  `winget install koalaman.shellcheck` 或 `scoop install shellcheck`。
- 在 macOS 与 Linux 上运行 `.ps1` 脚本需要 **PowerShell 7**（`pwsh`）。在 macOS 上执行
  `brew install powershell`，在 Linux 上请按照 learn.microsoft.com/powershell 中的说明安装。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Shell：运行文件 | 保存当前文件，在终端中从文件所在目录运行该文件。 |
| Shell：使用 ShellCheck 检查 | 保存当前文件，在后台执行 `shellcheck -f gcc <文件>`。 |

**可用范围。** 「运行文件」适用于 shell 脚本与 PowerShell 脚本，提供插件栏按钮、这些文档中的快捷键
`ctrl+alt+n`，以及文件、标签与编辑区右键菜单中的菜单项。「使用 ShellCheck 检查」适用于 shell 脚本，提供插件栏
按钮，并在同样的菜单中提供菜单项。Winc 依据扩展名 `.sh`、`.bash`、`.zsh`、`.ksh` 与 `.ash`，`.bashrc`、`.zshrc` 等文件名，以及
已打开文件首行中的解释器识别 shell 脚本。

**选择解释器。** 在 macOS 与 Linux 上，「运行文件」读取脚本的第一行。第一行为 `#!/usr/bin/env bash` 或
`#!/bin/zsh` 等 shebang 时，无论文件是否可执行，都以其中的解释器运行脚本。与 Linux 相同，解释器之后的全部内容
作为一个参数传入，因此 `#!/bin/bash -eu` 与 `#!/usr/bin/env -S bash -e` 均可使用。没有 shebang 时按扩展名决定：
`.bash` 使用 bash，`.zsh` 使用 zsh，`.ksh` 使用 ksh，其余使用 sh。`.bashrc` 等文件使用 bash，`.zshrc` 等文件使用
zsh。

**PowerShell。** `.ps1` 脚本在 macOS 与 Linux 上以 `pwsh -NoProfile -File` 运行，在 Windows 上以
`powershell -NoProfile -ExecutionPolicy Bypass -File` 运行。`-ExecutionPolicy Bypass` 只对本次运行生效，使脚本在
默认策略禁止运行脚本的 Windows 计算机上也能运行。通过组策略设置的策略仍然优先。模块文件（`.psm1`）与数据文件
（`.psd1`）无法运行。

**问题位置。** 「使用 ShellCheck 检查」将形如
`deploy.sh:3:6: note: Double quote to prevent globbing and word splitting. [SC2086]` 的检查结果作为诊断显示在文件中，
并附带 ShellCheck 代码。错误、警告与提示保持原有级别。再次运行时替换上一次的结果。在「运行文件」的终端输出中，
形如 `deploy.sh: line 3: foo: command not found`（bash）、`deploy.sh: 3: foo: not found`（dash）与
`deploy.sh:3: command not found: foo`（zsh）的错误行，以及形如 `At C:\scripts\deploy.ps1:3 char:1` 的 PowerShell
位置会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件并跳转到该行。

## 已知限制

- 在 Windows 上，「运行文件」只运行 `.ps1` 脚本。如需运行 shell 脚本，请在 WSL 中打开项目，命令将在 Linux 上运行。
- 「运行文件」会运行 shebang 指定的任何解释器。上表所列的程序涵盖常见的 shebang。shebang 指定 `dash`、`python3`
  等其他解释器时，这些程序同样会被启动。
- 「运行文件」不向脚本传递参数。
- ShellCheck 支持 sh、bash、dash 与 ksh，对 zsh 脚本报告错误。
- 「使用 ShellCheck 检查」发现问题时以非零状态退出，因此 Winc 还会显示一条注明问题数的通知。
- 在远程项目中，命令在远程主机上运行，远程主机须安装相应的解释器与 ShellCheck。
