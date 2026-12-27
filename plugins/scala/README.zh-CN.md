# Scala

[English](README.md) · 简体中文

使用 Scala CLI 运行 Scala 文件，使用 Scalafmt 格式化，以及编译、运行和测试 sbt 项目。Scala CLI 是官方的 Scala
运行工具，自 Scala 3.5 起，`scala` 命令即为 Scala CLI。

## 所需程序

| 程序      | 用途          | Windows 上的程序 |
| --------- | ------------- | ---------------- |
| scala-cli | 「运行文件」  | `scala-cli.exe`  |
| sbt       | sbt 相关命令  | `sbt.bat`        |
| scalafmt  | 「格式化文档」 | `scalafmt.exe` 或 `scalafmt.bat` |

只需安装实际使用的程序。sbt 需要 JDK，Scala CLI 在找不到 JDK 时会自动下载。

- **macOS：** 执行 `brew install Virtuslab/scala-cli/scala-cli` 与 `brew install sbt`，或使用 Coursier（执行
  `cs setup`，见 get-coursier.io）一并安装 JDK、Scala CLI 与 sbt。
- **Linux：** 使用 scala-cli.virtuslab.org 提供的安装脚本或软件包，以及 scala-sbt.org 提供的 sbt，或按上述方式
  使用 Coursier。
- **Windows：** 使用 scala-cli.virtuslab.org 提供的 Scala CLI 安装程序与 scala-sbt.org 提供的 sbt 安装程序。
  两者都会将各自的目录加入 `PATH`。

Scalafmt 请从 github.com/scalameta/scalafmt/releases 下载适用于当前系统的原生程序，命名为 `scalafmt`（Windows 上为
`scalafmt.exe`）并放入 `PATH` 中的目录。通过 Coursier 安装的版本每次运行都要启动 JVM，用时可能超过 Winc 在保存时
格式化的 3 秒上限，「格式化文档」的时限更长。Windows 上 Coursier 安装的是 `scalafmt.bat`，如需使用，请在插件设置中
将「Windows 上的 Scalafmt」设为 `scalafmt.bat`。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Scala：运行文件 | 保存当前文件，在终端中从文件所在目录执行 `scala-cli run <文件>`。适用于含有 main 方法的 `.scala` 文件与 `.sc` 脚本。 |
| Scala：sbt 编译 | 保存全部文件，在后台于项目目录执行 `sbt --batch compile`。 |
| Scala：sbt 运行 | 保存全部文件，在终端中于项目目录执行 `sbt run`。 |
| Scala：sbt 测试 | 保存全部文件，在终端中于项目目录执行 `sbt test`。 |

**可用范围。** 「运行文件」适用于 `.scala` 与 `.sc` 文件，提供插件栏按钮、Scala 文档中的快捷键
`ctrl+alt+n`，以及文件、标签与编辑区右键菜单中的菜单项。sbt 相关命令要求项目目录中存在 `build.sbt`，位于文件树
的目录右键菜单中。「sbt 编译」与「sbt 测试」在 Scala 文档中还提供插件栏按钮。

**问题。** 「sbt 编译」将编译器信息作为诊断显示在相应文件中，并区分错误与警告。本插件识别两种形式：形如
`[error] /path/Main.scala:3:5: not found: value foo` 的 Scala 2 与 Java 信息，以及形如
`[error] -- [E006] Not Found Error: /path/Main.scala:3:2` 的 Scala 3 标题行，后者的诊断显示错误类别与代码。
再次运行时替换上一次的结果。在终端中，这些信息、形如 `[error] ./Hello.scala:3:3` 的 Scala CLI 位置、「运行文件」
的调用栈行，以及「sbt 测试」中的 MUnit 失败行会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件
并跳转到该行。

**格式化。** 「格式化文档」与保存时格式化对 `.scala` 与 `.sc` 文件执行 `scalafmt`。项目须有写明 `version` 的
`.scalafmt.conf`，位于文件所在目录或 Git 仓库的根目录。在 Winc 设置中自行指定的格式化命令优先。

## 设置

| 设置 | 取值 | 默认值 |
| ---- | ---- | ------ |
| Windows 上的 Scalafmt | `scalafmt.exe`、`scalafmt.bat` | `scalafmt.exe` |

## 已知限制

- 原生版 Scalafmt 的版本须与 `.scalafmt.conf` 中的 `version` 一致，否则无法格式化。
- 即使 Metals 等语言服务器可以格式化，「格式化文档」也使用 Scalafmt。
- 「运行文件」只编译当前文件及其以 `//> using file` 指定的文件。使用了 sbt 项目中其他文件的类的文件无法编译，
  此时请使用「sbt 运行」。
- Scala CLI 将构建文件保存在文件旁的 `.scala-build` 目录中。
- Scala 3 将信息正文输出在标题行之后的各行中，因此诊断只显示错误类别，例如 `Not Found Error`。构建失败时，
  完整内容显示在通知中。
- ScalaTest 输出的失败文件名不含目录，因此其失败行不会成为链接。
- 「sbt 运行」启动项目的主类。存在多个主类时，sbt 在终端中询问要运行哪一个。
- Scala CLI 与 sbt 在首次使用时会下载库与编译器，Scala CLI 还可能下载 JDK。
- 项目目录中须含有 `build.sbt`。不识别子目录中的项目。
- 在远程项目中，命令在远程主机上运行，远程主机须安装相应工具。
