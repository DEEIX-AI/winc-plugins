# Nim

[English](README.md) · 简体中文

使用 `nim r` 编译并运行 Nim 文件，并构建与测试 nimble 包，在编辑器中显示编译错误与警告。

## 所需程序

本插件启动 `nim` 与 `nimble`。Nim 的安装包含 nimble。

| 系统    | 安装 Nim |
| ------- | -------- |
| macOS   | 执行 `brew install nim` |
| Linux   | 按 nim-lang.org/install 的说明使用 choosenim，或使用发行版的软件包，例如执行 `sudo apt install nim`。发行版的软件包往往低于当前版本 |
| Windows | 使用 nim-lang.org/install 提供的 zip 压缩包，并把其 `bin` 目录加入 `PATH`，或使用 choosenim。Nim 需要 C 编译器，压缩包中的 `finish.exe` 可以安装 MinGW-w64 |

Nim 经由 C 编译，因此须安装 C 编译器：macOS 上为 Xcode 命令行工具（执行 `xcode-select --install`），Linux 上为
GCC 或 Clang，Windows 上为 MinGW-w64。`nim` 与 `nimble` 须位于 Winc 所见的 `PATH` 中，使用 choosenim 时通常为
`~/.nimble/bin`。在 macOS 上，Winc 启动之后安装的程序须重新启动 Winc 才能找到。

## 命令

| 命令 | 位置 | 显示条件 | 作用 |
| ---- | ---- | -------- | ---- |
| Nim：运行文件 | 插件栏按钮、文件、标签与编辑区菜单 | `.nim` 文件 | 保存文件，在终端中从文件所在目录执行 `nim r --hints:off <文件>`，可以在终端中输入。Nim 编译到其缓存目录，而非文件旁 |
| Nim：Nimble 构建 | `.nim` 文件的插件栏按钮、目录菜单 | 项目含有 `.nimble` 文件 | 在后台执行 `nimble build`，错误与警告显示在编辑器中 |
| Nim：Nimble 测试 | `.nim` 文件的插件栏按钮、目录菜单 | 项目含有 `.nimble` 文件 | 在终端中执行 `nimble test` |

nimble 命令均在项目目录中运行，并先保存全部文件。

「运行文件」在 `.nim` 文件中的快捷键为 `ctrl+alt+n`。在 Nimble 项目中，`.nim` 文件的插件栏上显示「运行文件」
「使用 Nimble 构建」与「运行 Nimble 测试」。

**问题。** 「Nimble 构建」将形如 `src/demo.nim(4, 10) Error: undeclared identifier: 'x'` 的编译器信息连同级别
（错误、警告与提示）作为诊断显示，再次运行时替换上一次的结果。在其他命令的终端输出中，这类信息、`unittest`
中失败的检查以及形如 `/home/u/demo/src/demo.nim(12) demo` 的调用栈行会成为链接。按住 ⌘（Windows 与 Linux 上为
Ctrl）点击即可打开文件并跳转到该行。

## 已知限制

- 「运行文件」传入 `--hints:off`，因此不输出未使用变量等编译器提示。「Nimble 构建」保留这些提示。
- 形如 `template/generic instantiation of foo from here` 的行指向出错模板的调用处，显示为错误。
- 「Nimble 构建」可能会下载缺少的依赖。
- 项目目录中须含有 `.nimble` 文件。不识别子目录中的包。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 Nim。
