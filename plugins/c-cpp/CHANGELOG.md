# Changelog

## 1.2.2

- Read input of a debugged program from a terminal tab. Needs Winc 0.4.408 or later, and LLDB 23 or newer on Windows.

## 1.2.1

- List this plugin under `languages`, `debuggers`, `snippets` in the Winc plugin catalog.

## 1.2.0

- Provide the C and C++ language server.
- Provide the LLDB debugger for C and C++.
- Requires Winc 0.4.0 or later.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Run File with Arguments asks for program arguments and can remember them per project.
- Run File with Sanitizers builds with AddressSanitizer and UndefinedBehaviorSanitizer and runs the
  program, with clickable locations in the reports (macOS and Linux).
- Check File runs `-fsyntax-only` in the background, and the Check on save setting runs it after
  each save.
- Warnings setting (`-Wall`, `-Wextra`, `-Wpedantic`) and Extra flags setting, for example `-lm`.
- Notes are now reported as information, and the warning option in brackets as the problem code.
- Toolbar buttons for Run File with Sanitizers and Check File.
- 34 C snippets and 40 C++ snippets.
- The compilers are started through `sh` or `powershell`, so the plugin asks only for these two
  programs.

## 1.0.0

- Run File compiles the current C or C++ file into the temporary folder and runs it in the terminal.
- Compile File compiles in the background and shows GCC and Clang errors and warnings in the editor.
- Settings for the C and C++ compiler, the language standards and the optimization flag.
- Tab bar button and `ctrl+alt+n` for Run File in C and C++ files.
- English and Simplified Chinese interface text.
