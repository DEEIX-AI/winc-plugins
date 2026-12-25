# OCaml

[English](README.md) · 简体中文

使用 `ocaml` 顶层环境运行 OCaml 文件，并构建、运行、测试与格式化 dune 项目。

## 所需程序

本插件启动 `ocaml` 与 `dune`。请先使用 OCaml 包管理器 opam 安装 OCaml，再安装 dune：

| 系统    | 安装 OCaml 与 dune |
| ------- | ------------------ |
| macOS   | 执行 `brew install opam`，然后执行 `opam init` 与 `opam install dune`。也可以不使用 opam，直接执行 `brew install ocaml dune` |
| Linux   | Debian 与 Ubuntu：执行 `sudo apt install opam`，然后执行 `opam init` 与 `opam install dune`。Fedora：执行 `sudo dnf install opam`，然后执行相同的两步 |
| Windows | 执行 `winget install OCaml.opam`，然后执行 `opam init` 与 `opam install dune`。opam 自 2.2 版起支持 Windows |

「Dune 格式化」还需要 ocamlformat（执行 `opam install ocamlformat`），且项目目录中须有 `.ocamlformat` 文件。

`ocaml` 与 `dune` 须位于 Winc 所见的 `PATH` 中。opam 通过 `eval $(opam env)` 加入其 `bin` 目录，`opam init`
会询问是否将其写入 shell 配置。在 macOS 上，Winc 启动之后安装的程序须重新启动 Winc 才能找到。

## 命令

| 命令 | 位置 | 显示条件 | 作用 |
| ---- | ---- | -------- | ---- |
| OCaml：运行文件 | 插件栏按钮、快捷键 `ctrl+alt+n`、文件、标签与编辑区菜单 | `.ml` 文件 | 保存文件，在终端中从文件所在目录执行 `ocaml <文件>`，可以在终端中输入 |
| OCaml：Dune 构建 | OCaml 文件的插件栏按钮、目录菜单 | 项目含有 `dune-project` | 在后台执行 `dune build`，编译错误显示在编辑器中 |
| OCaml：Dune 运行 | 目录菜单 | 项目含有 `dune-project` | 询问可执行文件，然后在终端中执行 `dune exec <可执行文件>` |
| OCaml：Dune 测试 | OCaml 文件的插件栏按钮、目录菜单 | 项目含有 `dune-project` | 在终端中执行 `dune test` |
| OCaml：Dune 格式化 | 目录菜单 | 项目含有 `dune-project` | 在终端中执行 `dune fmt`，使用 ocamlformat 格式化项目 |

dune 命令均在项目目录中运行，并先保存全部文件。

**「Dune 运行」的输入。** 可执行文件默认为 `./bin/main.exe`，即 `dune init project` 生成的结构。也可以填写
可执行文件的公开名称，即 `dune` 文件中 `public_name` 声明的名称。该值按项目记住。选择命令时按住 ⌥
（Windows 与 Linux 上为 Alt）即可修改。

**问题。** 「Dune 构建」将形如 `File "bin/main.ml", line 3, characters 9-10:` 的编译器位置作为诊断显示在
相应行上。诊断的文字即该位置行，编译器的说明位于其后的输出与失败通知中。再次运行时替换上一次的结果。在其他
命令的终端输出中，这类位置以及形如 `Called from Dune__exe__Main in file "bin/main.ml", line 5` 的调用栈行会
成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件并跳转到该行。

## 已知限制

- 「运行文件」使用顶层环境，只能使用标准库。使用 opam 库的文件需要 dune 项目。
- OCaml 编译器将位置与说明分行输出，因此所有诊断均显示为错误，文字为位置行。dune 不视为错误的警告同样显示
  为错误。
- 「Dune 运行」只接受一个可执行文件，不接受参数。
- `dune fmt` 修改了文件时，会在应用修改之后报告失败。
- 项目目录中须含有 `dune-project`。不识别子目录中的 dune 项目。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 OCaml 与 dune。
