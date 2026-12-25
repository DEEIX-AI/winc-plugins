# Dart & Flutter

English · [简体中文](README.zh-CN.md)

Run Dart files, test, analyze and format Dart packages, and run, test and build Flutter apps. The
language server of the Dart SDK adds completion, navigation, problems and Format Document.

## Requirements

The plugin starts these programs:

| Program       | Platform        | Used for                                  |
| ------------- | --------------- | ----------------------------------------- |
| `dart`        | macOS and Linux | The Dart commands and the language server |
| `flutter`     | macOS and Linux | The Flutter commands                      |
| `powershell`  | Windows         | The Dart commands, which then start `dart` |
| `dart.exe`    | Windows         | The language server                       |
| `flutter.bat` | Windows         | The Flutter commands                      |

On Windows, `dart` is `dart.exe` in the Dart SDK but `dart.bat` in the Flutter SDK, so the Dart
commands start it through PowerShell, which finds either. Windows PowerShell comes with the system.

Install the Dart SDK, or the Flutter SDK, which includes Dart:

- **macOS:** `brew tap dart-lang/dart` and then `brew install dart` for Dart, or the Flutter SDK
  from flutter.dev with its `bin` folder added to `PATH`.
- **Linux:** the `dart` package from the Dart apt repository described on dart.dev, or the Flutter
  SDK from flutter.dev (also `sudo snap install flutter --classic`).
- **Windows:** `choco install dart-sdk` for Dart, or the Flutter SDK from flutter.dev with its
  `bin` folder added to `PATH`.

Building a Flutter app also needs the platform tools that `flutter doctor` reports, such as Android
Studio for Android and Xcode for iOS and macOS.

## Commands

| Command | What it does |
| ------- | ------------ |
| Dart: Run File | Saves the current file and runs `dart run <file>` in the terminal, from the file's folder. |
| Dart: Run Tests | Saves all files and runs `dart test` in the terminal, in the project folder. |
| Dart: Analyze | Saves all files and runs `dart analyze` in the background, in the project folder. |
| Dart: Format Project | Saves all files and runs `dart format .` in the background, in the project folder. |
| Dart: Get Packages | Saves all files and runs `dart pub get` in the terminal, in the project folder. |
| Flutter: Run | Saves all files and runs `flutter run` in the terminal, in the project folder. |
| Flutter: Run Tests | Saves all files and runs `flutter test` in the terminal, in the project folder. |
| Flutter: Build | Saves all files and runs `flutter build <target>` in the terminal, in the project folder. |
| Flutter: Get Packages | Saves all files and runs `flutter pub get` in the terminal, in the project folder. |

**Where they appear.** Run File is available for `.dart` files. It has a button on the plugin
toolbar, the key binding `ctrl+alt+n` in Dart documents, and an entry in the file, tab and editor
menus. The Dart project commands need `pubspec.yaml` in the project folder. The Flutter commands
need a file that `flutter create` writes: `.metadata`, `ios/Runner.xcodeproj`,
`macos/Runner.xcodeproj`, `windows/runner` or `linux/runner`. The project commands are in the
folder menu of the file tree. In Dart files the plugin toolbar also shows Dart: Run Tests when the
project has `pubspec.yaml`, and Flutter: Run in Flutter apps.

**Language server.** Winc offers to start `dart language-server` for Dart files when language servers
are turned on in the Winc settings. They are off by default. A server command of your own in the
settings takes precedence.

**Build target.** Flutter: Build asks for the target the first time: Android APK, iOS, Web, macOS,
Windows or Linux. The choice is remembered for the project. Hold ⌥ (Alt on Windows and Linux) while
choosing the command to change it. iOS and macOS build only on a Mac, Windows only on Windows and
Linux only on Linux.

**Problems.** Analyze shows errors, warnings and infos such as
`error - lib/main.dart:3:5 - Undefined name 'x'. - undefined_identifier` as diagnostics in the
files, and Format Project shows the location of code it cannot parse. A new run replaces the
previous results. In the terminal output of the other commands, compiler errors such as
`lib/main.dart:3:5: Error: Undefined name 'x'.`, stack frames with `file:///` paths and test
failure frames such as `test/app_test.dart 7:5  main.<fn>` become links. Hold ⌘ (Ctrl on Windows
and Linux) and click to open the file at that line.

## Known limits

- On Windows, Winc finds only `dart.exe` for the language server. With the `dart.bat` of the Flutter
  SDK, enter `dart language-server --protocol=lsp` as the server command for Dart in the Winc
  settings.
- Format Project rewrites every Dart file in the project folder. Use Format Document for the current
  file.
- Dart: Run Tests and Dart: Run File do not work for code that imports Flutter. Use the Flutter
  commands for Flutter apps.
- Flutter projects without any of the files above, for example very old projects, do not get the
  Flutter commands. Running `flutter create .` in the project folder adds the missing files.
- Stack frame links do not work for paths with characters that `file:///` URLs encode, such as
  spaces.
- Get Packages, Run Tests and the first build may download packages.
- In a remote project the commands run on the remote host, which needs Dart or Flutter installed.
