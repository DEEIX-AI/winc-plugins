# Erlang

[English](README.md) · 简体中文

使用 `escript` 运行 Erlang 脚本，并在 rebar3 项目中编译、测试与打开交互式环境，在编辑器中显示编译错误与警告。

## 所需程序

本插件启动 Erlang/OTP 自带的 `escript`，rebar3 命令还会启动 `rebar3`（Windows 上为 `rebar3.cmd`）。

| 系统    | 安装 Erlang/OTP 与 rebar3 |
| ------- | ------------------------- |
| macOS   | 执行 `brew install erlang rebar3` |
| Linux   | Debian 与 Ubuntu：执行 `sudo apt install erlang rebar3`。Fedora：执行 `sudo dnf install erlang rebar3`。发行版的软件包往往低于当前版本 |
| Windows | 使用 erlang.org 提供的 Erlang/OTP 安装程序，并把其 `bin` 目录加入 `PATH`。rebar3 须从 rebar3.org 下载 `rebar3` 脚本，放入 `PATH` 中的目录，并按 rebar3 文档的说明在其旁创建以 `escript.exe` 运行该脚本的 `rebar3.cmd` |

`escript` 与 `rebar3` 须位于 Winc 所见的 `PATH` 中。在 macOS 上，Winc 启动之后安装的程序须重新启动 Winc 才能
找到。

## 命令

| 命令 | 位置 | 显示条件 | 作用 |
| ---- | ---- | -------- | ---- |
| Erlang：运行文件 | 插件栏按钮、快捷键 `ctrl+alt+n`、文件、标签与编辑区菜单 | `.escript` 与 `.erl` 文件 | 保存文件，在终端中从文件所在目录执行 `escript <文件>`，可以在终端中输入 |
| Erlang：rebar3 编译 | Erlang 文件的插件栏按钮、目录菜单 | 项目含有 `rebar.config` | 在后台执行 `rebar3 compile`，错误与警告显示在编辑器中 |
| Erlang：rebar3 交互式环境 | 目录菜单 | 项目含有 `rebar.config` | 在终端中执行 `rebar3 shell`，打开已加载项目的 Erlang 交互式环境 |
| Erlang：rebar3 EUnit 测试 | Erlang 文件的插件栏按钮、目录菜单 | 项目含有 `rebar.config` | 在终端中执行 `rebar3 eunit` |
| Erlang：rebar3 Common Test 测试 | 目录菜单 | 项目含有 `rebar.config` | 在终端中执行 `rebar3 ct` |

rebar3 命令均在项目目录中运行，并先保存全部文件。

**「运行文件」。** escript 编译该文件，并以命令行参数调用其中的 `main/1` 函数。文件须定义 `main/1`，含有
`-module` 属性的文件还须导出该函数。文件第一行可以是 `#!/usr/bin/env escript` 这样的行，escript 会忽略它。

**问题。** 「rebar3 编译」将形如 `src/app_srv.erl:12:5: syntax error before: '}'` 与
`src/app_srv.erl:30:1: Warning: function helper/1 is unused` 的编译器信息作为诊断显示，再次运行时替换上一次的
结果。在其他命令的终端输出中，这类信息、形如 `(src/foo.erl, line 5)` 的调用栈、EUnit 失败位置以及形如
`{file,"test/app_SUITE.erl"},{line,21}` 的 Common Test 位置会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）
点击即可打开文件并跳转到该行。

## 已知限制

- 没有 `main/1` 的 `.erl` 模块无法通过「运行文件」运行，请在「rebar3 交互式环境」中调用。
- 在 Windows 上，rebar3 命令启动的是 `rebar3.cmd`。以其他名称（例如 `rebar3.exe` 或 `rebar3.ps1`）提供
  rebar3 的安装方式无法找到。
- OTP 模块的调用栈（例如 `(escript.erl, line 750)`）中的文件不在项目中，其链接无法打开。
- 项目目录中须含有 `rebar.config`。伞形应用请从其根目录使用。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 Erlang/OTP 与 rebar3。
