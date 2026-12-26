# Erlang

English · [简体中文](README.zh-CN.md)

Run Erlang scripts with `escript`, and compile, test and open a shell in rebar3 projects, with
compiler errors and warnings in the editor.

## Requirements

The plugin starts `escript`, which comes with Erlang/OTP, and `rebar3` (`rebar3.cmd` on Windows) for
the rebar3 commands.

| Platform | Install Erlang/OTP and rebar3 |
| -------- | ----------------------------- |
| macOS    | `brew install erlang rebar3` |
| Linux    | Debian and Ubuntu: `sudo apt install erlang rebar3`. Fedora: `sudo dnf install erlang rebar3`. Distribution packages are often older than the current release |
| Windows  | The Erlang/OTP installer from erlang.org, then add its `bin` folder to `PATH`. For rebar3, download the `rebar3` script from rebar3.org into a folder on `PATH` and create `rebar3.cmd` next to it that runs `escript.exe` on that script, as the rebar3 documentation describes |

`escript` and `rebar3` must be on the `PATH` that Winc sees. On macOS, programs installed after Winc
started are found after Winc restarts.

## Commands

| Command                    | Where                    | Shown when                    | What it does |
| -------------------------- | ------------------------ | ----------------------------- | ------------ |
| Erlang: Run File           | Plugin toolbar button, `ctrl+alt+n` key binding, file, tab and editor menus | `.escript` and `.erl` files | Saves the file and runs `escript <file>` in the terminal, from the file's folder, where you can type input |
| Erlang: rebar3 Compile     | Plugin toolbar button in Erlang files, folder menu | Project has `rebar.config`    | `rebar3 compile` in the background. Errors and warnings appear in the editor |
| Erlang: rebar3 Shell       | Folder menu              | Project has `rebar.config`    | `rebar3 shell` in the terminal, an Erlang shell with the project loaded |
| Erlang: rebar3 EUnit       | Plugin toolbar button in Erlang files, folder menu | Project has `rebar.config`    | `rebar3 eunit` in the terminal |
| Erlang: rebar3 Common Test | Folder menu              | Project has `rebar.config`    | `rebar3 ct` in the terminal |

The rebar3 commands run in the project folder and save all files first.

**Run File.** escript compiles the file and calls its `main/1` function with the command line
arguments. The file must define `main/1`. A file with a `-module` attribute must also export it. A
first line such as `#!/usr/bin/env escript` is allowed and ignored.

**Problems.** rebar3 Compile shows compiler messages such as `src/app_srv.erl:12:5: syntax error
before: '}'` and `src/app_srv.erl:30:1: Warning: function helper/1 is unused` as diagnostics. A new
run replaces the previous results. In the terminal output of the other commands, these messages,
stack frames such as `(src/foo.erl, line 5)`, EUnit failure locations and Common Test locations such
as `{file,"test/app_SUITE.erl"},{line,21}` become links. Hold ⌘ (Ctrl on Windows and Linux) and
click to open the file at that line.

## Known limits

- An `.erl` module without `main/1` cannot be run with Run File. Use rebar3 Shell and call it there.
- On Windows the rebar3 commands start `rebar3.cmd`. Installations that provide rebar3 under another
  name, such as `rebar3.exe` or `rebar3.ps1`, are not found.
- Stack frames from OTP modules, such as `(escript.erl, line 750)`, name files that are not in the
  project, so their links do not open.
- The project folder must contain `rebar.config`. Umbrella applications work from their root.
- In a remote project the commands run on the remote host, which needs Erlang/OTP and rebar3
  installed.
