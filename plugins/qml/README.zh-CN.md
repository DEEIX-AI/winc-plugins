# QML

[English](README.md) · 简体中文

通过 Qt 的 QML 语言服务器为 QML 文件提供补全、问题提示与跳转。

## 所需程序

本插件启动 `qmlls`，`PATH` 中没有 `qmlls` 时启动 `qmlls6`。该程序随 Qt 6 的 Qt Declarative 模块提供。请使用
Qt 安装程序或软件包管理工具安装 Qt，并确保该程序位于 `PATH` 中。

## 语言服务器

语言服务器默认关闭。开启后，即使本插件处于关闭状态，Winc 也会将其用于 QML 文件，并在需要时自动安装本插件。
Winc 设置中自行填写的命令优先。

项目目录为 `.qmlls.ini` 或 `CMakeLists.txt` 所在的目录。
