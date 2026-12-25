# Perl

[English](README.md) · 简体中文

运行 Perl 脚本，检查其语法，并使用 `prove` 运行项目的测试。

## 所需程序

本插件会启动以下程序：

| 程序        | 系统            | 用途                 |
| ----------- | --------------- | -------------------- |
| `perl`      | 全部            | 运行文件、语法检查   |
| `prove`     | macOS 与 Linux  | 运行测试             |
| `prove.bat` | Windows         | 运行测试             |

`prove` 随 Perl 提供。Perl 的安装方式如下：

- **macOS：** 可以使用系统自带的 Perl。如需较新的版本，请执行 `brew install perl`。
- **Linux：** 大多数发行版自带 Perl。否则请安装发行版的软件包，例如在 Debian 与 Ubuntu 上执行
  `sudo apt install perl`，在 Fedora 上执行 `sudo dnf install perl`，该软件包同时安装 `prove`。
- **Windows：** 使用 strawberryperl.com 提供的 Strawberry Perl，或执行
  `winget install StrawberryPerl.StrawberryPerl`。它将 `prove` 安装为 `prove.bat`，因此本插件启动该文件。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Perl：运行文件 | 保存当前文件，在终端中从文件所在目录执行 `perl <文件>`。 |
| Perl：语法检查 | 保存当前文件，在后台执行 `perl -c <文件>`，错误显示在编辑器中。 |
| Perl：运行测试 | 保存全部文件，在终端中于项目目录执行 `prove -lr t`。 |

**可用范围。** 「运行文件」适用于 `.pl` 与 `.t` 文件，提供插件栏按钮、Perl 文档中的快捷键 `ctrl+alt+n`，
以及文件、标签与编辑区右键菜单中的菜单项。「语法检查」适用于 `.pl`、`.pm` 与 `.t` 文件，在 Perl 文档中提供
插件栏按钮。「运行测试」要求项目目录中存在 `t` 目录，在 Perl 文档中提供插件栏按钮，并位于文件树的目录右键
菜单中。

**测试。** `prove -lr t` 将项目的 `lib` 目录加入 `@INC`，并运行 `t` 目录及其子目录中的全部 `.t` 文件。

**问题。** 「语法检查」将形如 `syntax error at script.pl line 4, near "print"` 的信息作为诊断显示在文件中，
再次运行时替换上一次的结果。在「运行文件」与「运行测试」的终端输出中，这类信息、`die` 与 `warn` 的位置，
以及形如 `#   at t/basic.t line 5.` 的 Test::More 失败行会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）
点击即可打开文件并跳转到该行。

## 已知限制

- `perl -c` 会执行 `BEGIN` 块以及以 `use` 加载的模块的代码，因此检查文件可能产生副作用。
- 「语法检查」从文件所在目录运行，不添加额外的库路径。项目中尚未安装的模块，例如 `lib` 中的模块，
  只有在 `PERL5LIB` 包含其所在目录时才能找到。
- Perl 输出的警告与错误没有区别，因此「语法检查」将编译期警告同样显示为错误。
- 「运行文件」始终使用 `PATH` 中的 `perl`。perlbrew 或 plenv 设置的环境只有在 Winc 的环境包含它们时才生效。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 Perl。
