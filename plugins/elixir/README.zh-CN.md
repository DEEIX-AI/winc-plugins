# Elixir

[English](README.md) · 简体中文

运行 Elixir 脚本，以及编译、测试和运行 Mix 项目，包括启动 Phoenix 服务器。

## 所需程序

本插件启动随 Elixir 提供的 `elixir` 与 `mix`。Elixir 需要 Erlang/OTP，下列安装方式会一并安装。

- **macOS：** 执行 `brew install elixir`。
- **Linux：** 使用发行版的软件包，例如执行 `sudo apt install elixir`，其版本往往低于当前版本，或使用 asdf 等
  版本管理工具。详见 elixir-lang.org/install.html。
- **Windows：** 使用 elixir-lang.org/install.html 提供的安装程序。安装程序将 Elixir 的 `bin` 目录加入 `PATH`，
  本插件从该目录启动 `elixir.bat` 与 `mix.bat`。

「Mix 编译」在 macOS 与 Linux 上通过 `sh` 与 `awk` 运行，在 Windows 上通过 `powershell` 运行，这些程序均为系统自带。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Elixir：运行文件 | 保存当前文件，在终端中从文件所在目录执行 `elixir <文件>`。 |
| Elixir：Mix 编译 | 保存全部文件，在后台于项目目录执行 `mix compile`。 |
| Elixir：Mix 测试 | 保存全部文件，在终端中于项目目录执行 `mix test`。 |
| Elixir：Mix 运行 | 保存全部文件，在终端中于项目目录执行 `mix run --no-halt`，应用将持续运行，直至连按两次 Ctrl+C。关闭下文的设置后改为执行 `mix run`，应用启动完成后即停止。 |
| Elixir：获取依赖 | 保存全部文件，在终端中于项目目录执行 `mix deps.get`。 |
| Elixir：启动 Phoenix 服务器 | 保存全部文件，在终端中于项目目录执行 `mix phx.server`。 |

**可用范围。** 「运行文件」适用于 `.exs` 与 `.ex` 文件，提供插件栏按钮、Elixir 文档中的快捷键
`ctrl+alt+n`，以及文件、标签与编辑区右键菜单中的菜单项。Mix 相关命令要求项目目录中存在 `mix.exs`。「启动
Phoenix 服务器」要求存在 Phoenix 端点 `lib/<应用>_web/endpoint.ex`，伞形项目中为
`apps/<应用>_web/lib/<应用>_web/endpoint.ex`。这些命令位于文件树的目录右键菜单中。在 Mix 项目的 Elixir 文件中，
插件栏上还有「Mix 编译」与「Mix 测试」按钮。

**问题。** 「Mix 编译」将编译器的错误与警告连同说明和位置作为诊断显示在相应文件中。Elixir 将说明与位置输出在
不同的行中，因此该命令将两者合并为形如 `lib/foo.ex:4:5: error: undefined variable "x"` 的行，附在输出中原有的
行之后。再次运行时替换上一次的结果。在其他命令的终端输出中，错误位置、调用栈行以及失败测试的位置会成为链接。
按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件并跳转到该行。

## 设置

| 设置 | 默认值 | 作用 |
| ---- | ------ | ---- |
| 保持应用运行 | 开启 | 「Mix 运行」传入 `--no-halt`。对于会自行结束的应用，请关闭此项。 |

## 已知限制

- 「运行文件」在 Mix 项目之外单独运行该文件。需要使用项目中模块的脚本，请在终端中执行 `mix run <文件>`。
- 诊断依赖 Elixir 1.14 及以上版本的信息格式。
- 在伞形项目中，Mix 输出的文件名可能相对于各应用的目录，此时诊断与链接无法找到对应文件。
- Elixir 自身的调用栈行，例如 `(elixir 1.17.0) lib/code.ex:1491`，也会显示为链接，但这些文件不在项目中。
- 「获取依赖」从 Hex 下载软件包，首次运行时可能会在终端中询问是否安装 Hex。
- 项目目录中须含有 `mix.exs`。不识别子目录中的项目。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 Elixir。
