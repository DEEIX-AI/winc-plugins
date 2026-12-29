# LaTeX

[English](README.md) · 简体中文

使用 `latexmk` 将 LaTeX 文档编译为 PDF，在文档改变时重新编译，以及清理辅助文件。本插件为工具插件，在命令
面板、文件、标签与编辑区的右键菜单以及 `.tex` 文件的插件栏中提供命令，不提供快捷键。

## 所需程序

本插件的命令只启动 `latexmk`，再由它按需运行 TeX 引擎以及 BibTeX 或 Biber。请安装包含 latexmk 的 TeX 发行版：

- **macOS：** 安装 MacTeX，例如执行 `brew install --cask mactex-no-gui`。其中已包含 latexmk。
- **Linux：** 使用发行版提供的 TeX Live，例如在 Debian 与 Ubuntu 上执行
  `sudo apt install latexmk texlive-latex-extra`。XeLaTeX 还需要 `texlive-xetex`，LuaLaTeX 还需要
  `texlive-luatex`。
- **Windows：** 安装 tug.org/texlive 提供的 TeX Live，其中已包含 latexmk 及其所需的 Perl，或者安装 MiKTeX。
  MiKTeX 中的 latexmk 需要 Perl，例如执行 `winget install StrawberryPerl.StrawberryPerl`。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| LaTeX：编译 PDF | 保存全部文件，在后台于文件所在目录执行 `latexmk -<引擎> -interaction=nonstopmode -file-line-error -synctex=1 <文件>`。成功后在 Winc 中打开 PDF。 |
| LaTeX：监视并重新编译 | 在终端中以 `-pvc -view=none` 执行同样的编译。文档或其使用的文件改变时，例如保存后，latexmk 会重新编译 PDF。按 Ctrl+C 停止。 |
| LaTeX：清理辅助文件 | 在后台执行 `latexmk -c <文件>`，删除 latexmk 生成的 `.aux`、`.log` 等辅助文件，保留 PDF。 |

**可用范围。** 这些命令适用于 `.tex` 文件，并位于文件、标签与编辑区的右键菜单中。`.tex` 文件的插件栏上还显示
两个按钮：「编译 PDF」在编译成功后于 Winc 中打开 PDF，以及「监视并重新编译」。

**监视。** 「监视并重新编译」不会另外启动 PDF 阅读器。请在 Winc 中打开 PDF，例如使用「编译 PDF」。Winc 会在
文件改变后重新载入已打开的 PDF，因此预览会随每次编译更新。

**问题。** 使用 `-file-line-error` 时，TeX 以 `./main.tex:12: Undefined control sequence.` 的形式报告错误。
「编译 PDF」将这些错误作为诊断显示在相应文件中，再次运行时替换上一次的结果。在「监视并重新编译」的终端输出中，
同样的行会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件并跳转到该行。

## 设置

| 设置 | 可选值 | 默认值 |
| ---- | ------ | ------ |
| TeX 引擎 | pdfLaTeX、XeLaTeX、LuaLaTeX | pdfLaTeX |
| 输出文件夹 | 相对于文档所在文件夹、以 `/` 结尾的路径，例如 `build/` | 空 |
| 辅助文件夹 | 文件夹路径，例如 `build/aux` | 空 |

XeLaTeX 与 LuaLaTeX 支持 Unicode 文本和系统字体。编写中文、日文或韩文文档时，请选用其中之一，例如配合
`ctex` 宏包使用。

两个文件夹对应 latexmk 的 `$out_dir` 和 `$aux_dir`，对三个命令都有效。留空时由 latexmk 及其 `latexmkrc` 决定。
“编译 PDF”会打开输出文件夹中的 PDF。

## 语言服务器

语言服务器默认关闭。开启后，即使本插件处于关闭状态，Winc 也会使用其中的声明，并在需要时自动安装本插件。

**语言服务器。** 为 LaTeX 文件启动 `texlab`。

缺少程序时，Winc 会显示安装命令。Winc 设置中自行填写的命令优先。

## 已知限制

- 这些命令编译当前文件。文档分为多个文件时，请从主文件运行命令。本插件不识别 `% !TEX root` 注释。
- 未定义的引用、过满的盒子等警告不作为诊断显示，因为 TeX 输出这类警告时不附带文件名。这些警告记录在 `.log`
  文件中。
- TeX 的输出每 79 个字符换行，因此路径较长的错误可能被拆成两行而无法识别。
- 编译失败时不会打开 PDF，通知中显示输出的末尾部分。
- latexmk 会读取文档所在目录中的 `latexmkrc` 或 `.latexmkrc` 文件。这类文件是由 latexmk 执行的 Perl 程序，
  因此请只编译您信任的文档。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 TeX。
