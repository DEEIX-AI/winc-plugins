# Swift

[English](README.md) · 简体中文

使用 `swift` 命令运行单个 Swift 文件，并构建、运行与测试 Swift 包。

## 所需程序

本插件只启动 `swift`。Swift 工具链的安装方式如下：

- **macOS：** 安装 Xcode，或执行 `xcode-select --install` 安装命令行工具。XCTest 需要完整的 Xcode，
  Swift Testing 在两者中均可使用。
- **Linux：** 使用 swift.org/install 提供的工具链，例如通过 `swiftly` 安装，具体步骤请按该页面中对应发行版的
  说明操作。
- **Windows：** 使用 swift.org/install 提供的工具链，或执行 `winget install Swift.Toolchain`。工具链需要该页面
  列出的 Visual Studio C++ 生成工具。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Swift：运行文件 | 保存当前文件，在终端中从文件所在目录执行 `swift <文件>`。 |
| Swift：构建 | 保存全部文件，在后台于项目目录执行 `swift build`。 |
| Swift：运行包 | 保存全部文件，在终端中于项目目录执行 `swift run`。 |
| Swift：运行测试 | 保存全部文件，在终端中于项目目录执行 `swift test`。 |
| Swift：解析依赖 | 保存全部文件，在终端中于项目目录执行 `swift package resolve`。 |

**可用范围。** 「运行文件」适用于 `.swift` 文件，提供插件栏按钮、Swift 文档中的快捷键 `ctrl+alt+n`，以及
文件、标签与编辑区右键菜单中的菜单项。其他命令要求项目目录中存在 `Package.swift`，并位于文件树的目录右键
菜单中。「构建」与「运行测试」在 Swift 文档中还提供插件栏按钮。

**问题。** 「构建」将形如 `Sources/App/Math.swift:4:12: error: cannot find 'missing' in scope` 的编译器错误与
警告作为诊断显示在相应文件中，再次运行时替换上一次的结果。在其他命令的终端输出中，这类信息以及形如
`Tests/AppTests/AppTests.swift:6: error: ...` 的 XCTest 失败行会成为链接。按住 ⌘（Windows 与 Linux 上为
Ctrl）点击即可打开文件并跳转到该行。

## 已知限制

- 「运行文件」以脚本方式运行文件，无法导入包中的其他文件或目标。包中的代码请使用「运行包」。
- 「运行包」要求包中只有一个可执行产品。有多个可执行产品时，请在终端中执行 `swift run <名称>`。
- Swift Testing 报告失败时只给出文件名，例如 `AppTests.swift:9:5`，因此本插件不将其转为链接。
- 首次执行「构建」与「运行包」时可能会下载依赖。
- 项目目录中须含有 `Package.swift`。不识别子目录中的包与 Xcode 项目。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 Swift。
