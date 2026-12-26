# Haskell

[English](README.md) · 简体中文

使用 `runghc` 运行 Haskell 文件，以及构建、运行和测试 Cabal 与 Stack 项目。

## 所需程序

| 程序   | 用途                    |
| ------ | ----------------------- |
| runghc | 「运行文件」，随 GHC 提供 |
| cabal  | Cabal 相关命令          |
| stack  | Stack 相关命令          |

只需安装实际使用的程序。GHCup 可以在三种系统上安装 GHC、cabal 与 Stack：

- **macOS 与 Linux：** 按照 www.haskell.org/ghcup 上的说明操作，然后执行 `ghcup tui` 选择所需工具。在 macOS
  上也可以执行 `brew install ghc cabal-install haskell-stack`。
- **Windows：** 执行 www.haskell.org/ghcup 上给出的 PowerShell 命令。Stack 也可以使用 haskellstack.org 提供的
  安装程序。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Haskell：运行文件 | 保存当前文件，在终端中从文件所在目录执行 `runghc <文件>`。 |
| Haskell：Cabal 构建 | 保存全部文件，在后台于项目目录执行 `cabal build`。 |
| Haskell：Cabal 运行 | 保存全部文件，在终端中于项目目录执行 `cabal run`。 |
| Haskell：Cabal 测试 | 保存全部文件，在终端中于项目目录执行 `cabal test --test-show-details=direct`，测试输出随运行实时显示。 |
| Haskell：Stack 构建 | 保存全部文件，在后台于项目目录执行 `stack build`。 |
| Haskell：Stack 运行 | 保存全部文件，在终端中于项目目录执行 `stack run`。 |
| Haskell：Stack 测试 | 保存全部文件，在终端中于项目目录执行 `stack test`。 |

**可用范围。** 「运行文件」适用于 `.hs` 与 `.lhs` 文件，提供插件栏按钮、Haskell 文档中的快捷键
`ctrl+alt+n`，以及文件、标签与编辑区右键菜单中的菜单项。Cabal 相关命令要求项目目录中存在 `.cabal` 文件或
`cabal.project`，Stack 相关命令要求项目目录中存在 `stack.yaml`。同时含有 `.cabal` 文件的 Stack 项目会同时
显示两组命令。这些命令位于文件树的目录右键菜单中。在 Cabal 项目的 Haskell 文件中，插件栏上还有「Cabal 构建」与
「Cabal 测试」按钮。Stack 相关命令没有插件栏按钮。

**问题。** 「Cabal 构建」与「Stack 构建」将形如 `src/Lib.hs:12:5: error: [GHC-88464]` 的 GHC 信息作为诊断
显示在相应文件中，区分错误与警告，并附带 GHC 错误代码，再次运行时替换上一次的结果。在其他命令的终端输出中，
这类信息、注明源代码位置的运行时错误，以及调用栈中的 `called at` 行会成为链接。按住 ⌘（Windows 与 Linux 上
为 Ctrl）点击即可打开文件并跳转到该行。

## 已知限制

- GHC 将信息正文输出在位置之后的各行中，因此诊断只显示第一行，例如 `error: [GHC-88464]`。构建失败时，完整
  内容显示在通知中，GHC 代码可以在 errors.haskell.org 查询。
- 「运行文件」只能使用 GHC 自身已知的软件包。导入了 Cabal 或 Stack 项目中软件包的文件会以
  `Could not find module` 报错，此时请使用「Cabal 运行」或「Stack 运行」。
- 「Cabal 运行」要求项目只含有一个可执行文件。含有多个可执行文件时，cabal 要求指定目标，命令失败。
  「Stack 运行」启动项目中的第一个可执行文件。
- 在含有多个软件包的 Cabal 项目中，GHC 输出的文件名相对于各软件包的目录，因此诊断与链接只能找到位于项目
  目录本身的软件包中的文件。
- 首次构建可能会下载软件包，Stack 还可能会下载 GHC。
- 项目目录中须含有 `.cabal` 文件、`cabal.project` 或 `stack.yaml`。不识别子目录中的项目。
- 在远程项目中，命令在远程主机上运行，远程主机须安装相应工具。
