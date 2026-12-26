# QML

English · [简体中文](README.zh-CN.md)

Completion, problems and navigation for QML files through the QML language server of Qt.

## Requirements

The plugin starts `qmlls`, or `qmlls6` when `qmlls` is not on `PATH`. It comes with Qt 6 in the Qt
Declarative module. Install Qt with the Qt installer or your package manager, and make sure the
program is on `PATH`.

## Language server

Language servers are off by default. When they are on, Winc uses this plugin for QML files even
while the plugin itself is off, and installs the plugin when it is needed. A command of your own in
the Winc settings comes first.

The project folder is the one with `.qmlls.ini` or `CMakeLists.txt`.
