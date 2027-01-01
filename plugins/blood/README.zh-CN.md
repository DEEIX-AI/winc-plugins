# Blood

[English](README.md) · 简体中文

为 [Blood](https://github.com/anomalyco/blood) 提供语法高亮、语言服务器与调试器，以及运行、构建、
检查、测试和 lint 命令。语法高亮参照 Blood 仓库 `editors` 目录中的语法定义编写。

## 所需程序

语法高亮不需要任何程序。其他功能需要 `blood`。请使用
[Blood 说明文档](https://github.com/anomalyco/blood/blob/HEAD/README.zh.md)中的安装脚本安装，并确保 `blood`
位于 `PATH` 中。安装脚本将其放在 `~/.blood/bin`。

调试还需要 `lldb-dap`。在 macOS 上，它包含在 Xcode 及其命令行工具中（`xcode-select --install`）。在 Linux 上，
它包含在发行版的 LLDB 软件包中。

「构建」「检查」「Lint」与测试命令通过一小段 `sh` 脚本运行，在 Windows 上为 PowerShell 脚本。脚本查找项目所在
的目录，并在结果中写入完整路径。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Blood：运行文件 | 在终端中执行 `blood run <文件>`。文件可以属于某个项目，也可以是独立脚本。 |
| Blood：测试文件 | 在终端中执行 `blood test <文件>`。 |
| Blood：运行项目 | 在终端中执行 `blood run`。 |
| Blood：构建 | 在后台执行 `blood build`。 |
| Blood：检查 | 在后台执行 `blood check`。 |
| Blood：运行测试 | 在终端中执行 `blood test`。 |
| Blood：Lint | 在后台执行 `blood lint`。 |

所有命令都会先保存全部文件。项目是当前文件所属的项目，或右键点击的目录，因此项目也可以位于打开的目录的
子目录中。「运行项目」与「构建」使用最近的 `package.blood`，其他命令在有工作区时使用整个工作区。

**可用范围。** 「运行文件」适用于 `.blood` 文件，提供插件栏按钮、Blood 文档中的快捷键 `ctrl+alt+n`，以及文件、
标签与编辑区右键菜单中的菜单项。打开的目录中含有 Blood 项目（最多两层子目录）时，
提供其他命令。「测试文件」位于文件、标签与编辑区右键菜单中，项目命令位于文件树的目录
右键菜单中。「检查」与「运行测试」在 Blood 文档中还提供插件栏按钮。

**问题。** 「构建」「检查」与「Lint」将错误与 lint 结果显示在相应文件中，lint 的 advice 显示为提示。再次运行时替换
上一次的结果。在其他
命令的终端输出中，错误与失败的断言会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件并跳转到
该行。

## 语言服务器

语言服务器开启时，Winc 为 Blood 文件启动 `blood lsp`。它在输入时显示错误，并提供悬停信息、转到定义、符号与
折叠。Blood 目前还不提供补全、重命名、查找引用与格式化。

项目目录为 `workspace.blood` 所在的目录，没有时为最近的 `package.blood` 所在目录。Winc 设置中自行填写的命令
优先。

## 调试

打开某个包中的 `.blood` 文件，点击行号左侧设置断点，然后开始调试，不需要任何配置。Winc 使用
`blood build --dev --symbols` 将该文件所属的包构建到 `~/.cache/winc-blood`，并在 LLDB 中启动程序。构建失败时，
错误显示在调试面板的输出中。

Winc 0.4.408 或更高版本会为程序打开一个终端标签页，显示它的输出并接收输入。

需要传入参数时，在 `.winc/run.json` 中添加配置。

```json
{
  "debug": [
    { "name": "Blood with arguments", "type": "blood", "args": ["--name", "value"] }
  ]
}
```

启动该配置时须打开包中的某个文件。

## 已知限制

- Windows 上不能调试，因为 Blood 在 Windows 上不写入调试器所需的行信息。不属于任何包的脚本不能调试。
- 某一行含有非 ASCII 文字时，「构建」「检查」或「Lint」标出的位置可能偏左几个字符，因为 Blood 按字符计数，
  Winc 按字节计数。语言服务器不受影响。
- 在远程项目中，所有程序都在远程主机上运行，远程主机须安装 Blood。
