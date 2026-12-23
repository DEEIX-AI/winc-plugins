# .NET

[English](README.md) · 简体中文

使用 `dotnet` 命令运行、构建、测试、发布与监视 C#、F# 和 Visual Basic 项目，并运行单个 C# 文件与 F# 脚本。Winc
已经为 C# 与 F# 自动选择语言服务器与格式化工具，因此本插件不声明这两项。

## 所需程序

本插件调用 `dotnet`（在 macOS / Linux 上通过 `sh`、在 Windows 上通过 `powershell` 进行项目目标自动探测）。请安装 .NET SDK，仅安装运行时并不足够：

- **macOS：** 使用 dot.net 提供的安装程序，或执行 `brew install --cask dotnet-sdk`。
- **Linux：** 使用发行版的软件包，例如在 Ubuntu 上执行 `sudo apt install dotnet-sdk-10.0`，在 Fedora 上执行
  `sudo dnf install dotnet-sdk-10.0`，或使用 dot.net 提供的 `dotnet-install.sh` 脚本。
- **Windows：** 使用 dot.net 提供的安装程序，或执行 `winget install Microsoft.DotNet.SDK.10`。

「运行 C# 文件」需要 .NET 10 或更高版本，其他命令适用于任何受支持的 SDK。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| .NET：运行 C# 文件 | 保存当前文件，在终端中从文件所在目录执行 `dotnet run <文件>`。 |
| .NET：运行 F# 脚本 | 保存当前文件，在终端中从文件所在目录执行 `dotnet fsi <文件>`。 |
| .NET：运行 | 保存全部文件，在终端中于项目目录执行 `dotnet run --project <项目文件>`。 |
| .NET：监视运行 | 保存全部文件，在终端中于项目目录执行 `dotnet watch run --project <项目文件>`。文件改变时重新启动程序或进行热重载。 |
| .NET：构建 | 保存全部文件，在后台于解决方案或项目所在目录执行 `dotnet build`。 |
| .NET：测试 | 保存全部文件，在终端中于解决方案或项目所在目录执行 `dotnet test`。 |
| .NET：清理 | 在后台于解决方案或项目所在目录执行 `dotnet clean`。 |
| .NET：还原依赖 | 保存全部文件，在终端中于解决方案或项目所在目录执行 `dotnet restore`。 |
| .NET：发布 | 保存全部文件，在终端中于项目目录执行 `dotnet publish <项目文件> -c Release`。 |
| .NET：发布到目录 | 保存全部文件，在终端中于项目目录执行 `dotnet publish <项目文件> -c Release -o <输出目录>`。 |
| .NET：使用发布配置发布 | 保存全部文件，在终端中于项目目录执行 `dotnet publish <项目文件> -c Release -p:PublishProfileFullPath=<配置文件.pubxml>`。 |

**可用范围。** 「运行 C# 文件」适用于 `.cs` 文件，提供插件栏按钮、C# 文档中的快捷键 `ctrl+alt+n`，以及文件、
标签与编辑区右键菜单中的菜单项。「运行 F# 脚本」适用于 `.fsx` 文件，提供插件栏按钮、F# 文档中的快捷键
`ctrl+alt+n` 与相同的菜单项。项目命令要求项目目录或其下一至两级子目录中存在 `.csproj`、`.fsproj`、`.vbproj`、`.sln` 或 `.slnx`
文件，其中「运行」「构建」「测试」「清理」「还原依赖」「监视运行」与「发布」位于文件树的目录右键菜单中，
「发布到目录」与「使用发布配置发布」可在命令面板中调用。在这样的项目中，源文件（`.cs`、`.fs`、`.fsi`、`.vb`、`.razor`）以及项目与
解决方案文件的插件栏上还有「构建」与「测试」按钮。

**解决方案与项目。** 「构建」「测试」「清理」与「还原依赖」从当前文件所在目录或在文件树中选择的目录开始，逐级向上
查找到项目目录为止，使用最近的解决方案。没有解决方案时，以相同方式使用最近的项目文件。两者都没有时，使用项目目录的
一级子目录中唯一的解决方案，没有解决方案则使用唯一的项目文件。`dotnet` 在找到的文件所在目录中运行，因此其中的
`global.json` 会生效。该目录含有一个解决方案以及项目文件时，使用解决方案。

**项目文件与发布参数。** 首次执行「运行」「监视运行」或「发布」相关命令时询问项目文件。默认值依次在项目目录、
`src/*/` 以及其他子目录中查找，取第一个 `.csproj`、`.fsproj` 或 `.vbproj` 文件。「发布到目录」还会询问目标输出目录，
「使用发布配置发布」会询问已有的 `.pubxml` 文件（默认依次在 `Properties/PublishProfiles/`、
`src/*/Properties/PublishProfiles/` 或 `*/Properties/PublishProfiles/` 中查找第一个匹配项）。所选的值均按项目记住，
选择命令时按住 ⌥（Windows 与 Linux 上为 Alt）即可修改。项目目录中只有解决方案文件时同样适用。

**问题。** 「构建」将形如 `Program.cs(7,9): error CS0103: The name 'missing' does not exist in the current context`
的编译器错误与警告作为诊断显示在相应文件中，适用于 C#、F# 与 Visual Basic，再次运行时替换上一次的结果。在
其他命令的终端输出中，这类信息以及形如 `at App.Program.Main() in /src/App/Program.cs:line 12` 的调用栈行会
成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件并跳转到该行。

## 已知限制

- 「运行 C# 文件」适用于项目目录之外的独立 `.cs` 文件。项目中的文件请使用「运行」。
- 「构建」「测试」「清理」与「还原依赖」需要已打开的文件或在文件树中选择的目录，因此没有打开文件时无法从命令面板运行。
- 同一目录含有多个解决方案，或含有多个项目文件而没有解决方案时，`dotnet` 以错误 MSB1011 停止。请在终端中带上文件名执行命令。
- `global.json` 选用 Microsoft.Testing.Platform，且解决方案与项目文件位于同一目录时，「测试」可能失败，因为此时
  `dotnet test` 要求使用 `--solution`。请在终端中执行 `dotnet test --solution <文件>`。
- 调用栈链接要求输出为英文。本地化的 .NET 信息使用其他措辞。
- 「还原依赖」与首次构建可能会下载 NuGet 包。
- 发布相关命令固定传入 `-c Release`，且 `dotnet publish` 不会从 `.pubxml` 中读取 `<Configuration>`。如需使用其他构建配置，请在终端中显式指定 `-c`，例如 `dotnet publish MyApp.csproj -c Debug -p:PublishProfile=FolderProfile`。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 .NET SDK。
