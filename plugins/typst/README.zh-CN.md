# Typst 实时预览

[English](README.md) · 简体中文

在 Winc 中，于源码旁显示 `.typ` 文件的排版页面，并随每次编辑更新。打开文件后选择**分栏**即可。语言设为 Typst 的未命名文档同样可用。

插件清单要求 Winc 版本为 `>=0.4.0`。

## 运行要求

插件运行本机程序 `.winc-bin/winc-typst`（Windows 上为 `winc-typst.exe`），其中包含 Typst 0.15.1，无需安装 Typst 命令行工具。插件不访问网络。

插件申请访问所有文件，以便预览项目文件夹之外的文件。它只读取文档及其引用的文件，并按下文所述查找主文件，只向 Winc 的临时文件夹写入页面图像。

## 预览

- 页面与源码同步滚动，并可相互跳转。
- 可以选择、查找和复制文字，也可以打开链接。
- 错误和警告会标出源码中的位置。源码有错误时，仍显示上一次成功的页面。

## 项目文件

相对路径以所在文件为起点。以 `/` 开头的路径从 Winc 中打开的项目文件夹开始，找不到文件或文档不在项目中时，从文档所在文件夹开始。已打开文件中未保存的内容也会生效。

在 Winc 中保存被引用的文件，或打开的文件夹中被引用的文件有改动时，预览也会更新。插件不下载 Typst 包，请事先将其放入 Typst 的本地包目录。

### 文档的一部分

被其他文件引入的文件显示在整篇文档中它所在的位置。插件在该文件所在文件夹及向上两层文件夹的 `.typ` 文件中查找 `#include`，不超出 Winc 中打开的文件夹，并逐层找到最外层的文件。

在前 20 行内用注释可以指定主文件，路径以注释所在文件为起点：

```typst
// !TYPST main = ../main.typ
```

写该文件自己的名字，则只显示这个文件。在 SSH 主机上只使用这种注释。

## 字体

预览使用系统字体和 Typst 自带字体。字体相同时，分页与 `typst compile` 一致。安装新字体后请重启 Winc。中文文档建议指定字体，例如在 macOS 上：

```typst
#set text(font: ("Libertinus Serif", "Songti SC"), lang: "zh")
```

## 限制

- 最多同时显示四个预览。
- 文档最多 4096 页。引用的每个文件不超过 16 MiB，总计不超过 128 MiB。

## 构建

在仓库根目录运行：

```sh
cargo build --release --locked -p winc-typst
mkdir -p plugins/typst/.winc-bin
cp target/release/winc-typst plugins/typst/.winc-bin/
```

在 Windows 上，请改为复制 `winc-typst.exe`。
