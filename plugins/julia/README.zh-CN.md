# Julia

[English](README.md) · 简体中文

使用 `julia` 命令运行 Julia 文件与项目、实例化项目环境并运行包的测试。

## 所需程序

本插件只启动 `julia`。请使用官方安装工具 juliaup 安装 Julia：

- **macOS 与 Linux：** 执行 `curl -fsSL https://install.julialang.org | sh`，在 macOS 上也可执行
  `brew install juliaup`。
- **Windows：** 执行 `winget install --name Julia --id 9NJNWW8PVKMN -e -s msstore`，或从 Microsoft Store 安装 Julia。

juliaup 会将 `julia` 加入 `PATH` 并保持其为最新版本。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Julia：运行文件 | 保存当前文件，在终端中从文件所在目录执行 `julia <文件>`。 |
| Julia：运行项目 | 保存全部文件，在终端中于项目目录执行 `julia --project=@. <入口文件>`。 |
| Julia：实例化项目 | 保存全部文件，在终端中于项目目录执行 `julia --project -e "using Pkg; Pkg.instantiate()"`。 |
| Julia：运行测试 | 保存全部文件，在终端中于项目目录执行 `julia --project -e "using Pkg; Pkg.test()"`。 |

**可用范围。** 「运行文件」适用于 `.jl` 文件，提供插件栏按钮、Julia 文档中的快捷键 `ctrl+alt+n`，以及文件、标签
与编辑区右键菜单中的菜单项。其他命令要求项目目录中存在 `Project.toml`，位于文件树的目录右键菜单中。在这样的项目
中，Julia 文件的插件栏上还显示「运行包测试」按钮，用于「运行测试」。

**环境。** 「运行文件」使用默认环境，适合只需要标准库和全局安装的包的脚本。「运行项目」「实例化项目」与「运行
测试」使用项目的 `Project.toml` 所描述的环境。「实例化项目」下载并安装 `Manifest.toml` 中列出的包，没有清单文件
时依据 `Project.toml` 解析依赖。

**入口文件。** 首次运行「运行项目」时询问入口文件。默认值为 `main.jl`、`run.jl`、`app.jl`、`src/main.jl`、
`scripts/main.jl` 与 `scripts/run.jl` 中第一个存在的文件。所选的值按项目记住。选择命令时按住 ⌥（Windows 与
Linux 上为 Alt）即可修改。

**问题位置。** 在终端输出中，形如 `@ Main /home/me/proj/src/run.jl:3` 的栈帧、形如
`in expression starting at main.jl:7` 的位置、形如 `# Error @ bad.jl:2:5` 的解析错误，以及形如
`Test Failed at test/runtests.jl:5` 的测试失败会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件
并跳转到该行。

## 已知限制

- 「运行测试」运行的是包的测试，因此 `Project.toml` 须含有 `name` 与 `uuid`，测试须位于 `test/runtests.jl`。
- Julia 在栈信息中将用户主目录下的文件显示为 `~/...`，这类栈帧可能无法成为链接。
- 在一次会话中首次加载某个包时，Julia 需要编译代码，因此启动较慢。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 Julia。
