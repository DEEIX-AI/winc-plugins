# Elixir

English · [简体中文](README.zh-CN.md)

Run Elixir scripts, and compile, test and run Mix projects, including the Phoenix server.

## Requirements

The plugin starts `elixir` and `mix`, which come with Elixir. Elixir needs Erlang/OTP, which the
installers below bring along.

- **macOS:** `brew install elixir`.
- **Linux:** the distribution package, for example `sudo apt install elixir`, which is often older
  than the current release, or a version manager such as asdf. See elixir-lang.org/install.html.
- **Windows:** the installer linked from elixir-lang.org/install.html. It adds Elixir's `bin`
  folder to `PATH`, and the plugin starts `elixir.bat` and `mix.bat` from there.

Mix Compile runs through `sh` and `awk` on macOS and Linux and through `powershell` on Windows,
which are part of the system.

## Commands

| Command | What it does |
| ------- | ------------ |
| Elixir: Run File | Saves the current file and runs `elixir <file>` in the terminal, from the file's folder. |
| Elixir: Mix Compile | Saves all files and runs `mix compile` in the background, in the project folder. |
| Elixir: Mix Test | Saves all files and runs `mix test` in the terminal, in the project folder. |
| Elixir: Mix Run | Saves all files and runs `mix run --no-halt` in the terminal, in the project folder, so the application keeps running until you press Ctrl+C twice. With the setting below turned off, it runs `mix run`, which stops once the application has started. |
| Elixir: Get Dependencies | Saves all files and runs `mix deps.get` in the terminal, in the project folder. |
| Elixir: Start Phoenix Server | Saves all files and runs `mix phx.server` in the terminal, in the project folder. |

**Where they appear.** Run File is available for `.exs` and `.ex` files. It has a button on the
plugin toolbar, the key binding `ctrl+alt+n` in Elixir documents, and an entry in the file, tab and
editor menus. The Mix commands need `mix.exs` in the project folder. Start Phoenix Server needs a
Phoenix endpoint, `lib/<app>_web/endpoint.ex`, or `apps/<app>_web/lib/<app>_web/endpoint.ex` in an
umbrella project. These commands are in the folder menu of the file tree. In Elixir files of a Mix
project, the plugin toolbar also shows Mix Compile and Mix Test.

**Problems.** Mix Compile shows compiler errors and warnings as diagnostics in the files, with the
message and the position. Elixir prints the message and the position on different lines, so the
command joins them into lines such as `lib/foo.ex:4:5: error: undefined variable "x"`, which appear
after the original lines in its output. A new run replaces the previous results. In the terminal
output of the other commands, error positions, stack trace lines and the locations of failed tests
become links. Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that line.

## Settings

| Setting | Default | Effect |
| ------- | ------- | ------ |
| Keep the application running | On | Mix Run passes `--no-halt`. Turn it off for applications that finish on their own. |

## Known limits

- Run File runs the file on its own, outside the Mix project. For scripts that need the project's
  modules, run `mix run <file>` in a terminal.
- Diagnostics need the message formats of Elixir 1.14 or later.
- In an umbrella project, Mix may print file names relative to each application folder, so those
  diagnostics and links do not find their files.
- Stack trace lines of Elixir itself, such as `(elixir 1.17.0) lib/code.ex:1491`, also look like
  links, but the files are not in the project.
- Get Dependencies downloads packages from Hex, and the first time it may ask in the terminal to
  install Hex.
- The project folder must contain `mix.exs`. Projects in subfolders are not detected.
- In a remote project the commands run on the remote host, which needs Elixir installed.
