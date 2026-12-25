# Dart & Flutter

[English](README.md) · 简体中文

运行 Dart 文件，测试、分析与格式化 Dart 包，并运行、测试与构建 Flutter 应用。Dart SDK 的语言服务器提供
补全、跳转、问题与「格式化文档」。

## 所需程序

本插件会启动以下程序：

| 程序          | 系统            | 用途                                   |
| ------------- | --------------- | -------------------------------------- |
| `dart`        | macOS 与 Linux  | Dart 命令与语言服务器                  |
| `flutter`     | macOS 与 Linux  | Flutter 命令                           |
| `powershell`  | Windows         | Dart 命令，由其启动 `dart`             |
| `dart.exe`    | Windows         | 语言服务器                             |
| `flutter.bat` | Windows         | Flutter 命令                           |

在 Windows 上，Dart SDK 中的 `dart` 为 `dart.exe`，Flutter SDK 中的 `dart` 则为 `dart.bat`，因此 Dart 命令经由
PowerShell 启动 `dart`，两种形式均可找到。Windows PowerShell 随系统提供。

请安装 Dart SDK，或安装包含 Dart 的 Flutter SDK：

- **macOS：** 依次执行 `brew tap dart-lang/dart` 与 `brew install dart` 安装 Dart，或使用 flutter.dev 提供的
  Flutter SDK，并将其中的 `bin` 目录加入 `PATH`。
- **Linux：** 使用 dart.dev 所述 Dart apt 软件源中的 `dart` 软件包，或使用 flutter.dev 提供的 Flutter SDK
  （也可以执行 `sudo snap install flutter --classic`）。
- **Windows：** 执行 `choco install dart-sdk` 安装 Dart，或使用 flutter.dev 提供的 Flutter SDK，并将其中的
  `bin` 目录加入 `PATH`。

构建 Flutter 应用还需要 `flutter doctor` 列出的平台工具，例如用于 Android 的 Android Studio，以及用于 iOS 与
macOS 的 Xcode。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Dart：运行文件 | 保存当前文件，在终端中从文件所在目录执行 `dart run <文件>`。 |
| Dart：运行测试 | 保存全部文件，在终端中于项目目录执行 `dart test`。 |
| Dart：分析代码 | 保存全部文件，在后台于项目目录执行 `dart analyze`。 |
| Dart：格式化项目 | 保存全部文件，在后台于项目目录执行 `dart format .`。 |
| Dart：获取依赖包 | 保存全部文件，在终端中于项目目录执行 `dart pub get`。 |
| Flutter：运行 | 保存全部文件，在终端中于项目目录执行 `flutter run`。 |
| Flutter：运行测试 | 保存全部文件，在终端中于项目目录执行 `flutter test`。 |
| Flutter：构建 | 保存全部文件，在终端中于项目目录执行 `flutter build <目标>`。 |
| Flutter：获取依赖包 | 保存全部文件，在终端中于项目目录执行 `flutter pub get`。 |

**可用范围。** 「运行文件」适用于 `.dart` 文件，提供插件栏按钮、Dart 文档中的快捷键 `ctrl+alt+n`，以及文件、
标签与编辑区右键菜单中的菜单项。Dart 项目命令要求项目目录中存在 `pubspec.yaml`。Flutter 命令要求存在
`flutter create` 生成的以下文件之一：`.metadata`、`ios/Runner.xcodeproj`、`macos/Runner.xcodeproj`、
`windows/runner` 或 `linux/runner`。项目命令位于文件树的目录右键菜单中。项目含有 `pubspec.yaml` 时，Dart 文件的
插件栏上还有「Dart：运行测试」按钮，在 Flutter 应用中还有「Flutter：运行」按钮。

**语言服务器。** 在 Winc 设置中开启语言服务器后，Winc 会在打开 Dart 文件时提议启动 `dart language-server`。
语言服务器默认关闭。设置中自行填写的服务器命令优先。

**构建目标。** 首次运行「Flutter：构建」时询问构建目标：Android APK、iOS、Web、macOS、Windows 或 Linux。
所选的值按项目记住。选择命令时按住 ⌥（Windows 与 Linux 上为 Alt）即可修改。iOS 与 macOS 只能在 Mac 上构建，
Windows 只能在 Windows 上构建，Linux 只能在 Linux 上构建。

**问题。** 「分析代码」将形如 `error - lib/main.dart:3:5 - Undefined name 'x'. - undefined_identifier` 的错误、
警告与提示信息作为诊断显示在相应文件中，「格式化项目」则标出无法解析的代码位置，再次运行时替换上一次的结果。
在其他命令的终端输出中，形如 `lib/main.dart:3:5: Error: Undefined name 'x'.` 的编译错误、带有 `file:///` 路径
的调用栈行，以及形如 `test/app_test.dart 7:5  main.<fn>` 的测试失败行会成为链接。按住 ⌘（Windows 与 Linux 上
为 Ctrl）点击即可打开文件并跳转到该行。

## 已知限制

- 在 Windows 上，Winc 只查找 `dart.exe` 作为语言服务器。使用 Flutter SDK 的 `dart.bat` 时，请在 Winc 设置中为
  Dart 填写服务器命令 `dart language-server --protocol=lsp`。
- 「格式化项目」会改写项目目录中的全部 Dart 文件。只格式化当前文件时，请使用「格式化文档」。
- 「Dart：运行测试」与「Dart：运行文件」不适用于导入 Flutter 的代码。Flutter 应用请使用 Flutter 命令。
- 不含上述任何文件的 Flutter 项目，例如很早以前创建的项目，不会出现 Flutter 命令。在项目目录中执行
  `flutter create .` 即可补齐缺少的文件。
- 路径中含有空格等会在 `file:///` 地址中编码的字符时，调用栈链接无法使用。
- 「获取依赖包」、运行测试与首次构建可能会下载软件包。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 Dart 或 Flutter。
