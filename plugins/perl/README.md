# Perl

English · [简体中文](README.zh-CN.md)

Run Perl scripts, check their syntax and run the project's tests with `prove`.

## Requirements

The plugin starts these programs:

| Program     | Platform        | Used for                       |
| ----------- | --------------- | ------------------------------ |
| `perl`      | All             | Run File, Syntax Check         |
| `prove`     | macOS and Linux | Run Tests                      |
| `prove.bat` | Windows         | Run Tests                      |

`prove` comes with Perl. Install Perl:

- **macOS:** the system Perl works. For a current version, `brew install perl`.
- **Linux:** most distributions include Perl. Otherwise install the distribution package, for
  example `sudo apt install perl` on Debian and Ubuntu, or `sudo dnf install perl` on Fedora, which
  also installs `prove`.
- **Windows:** Strawberry Perl from strawberryperl.com, or
  `winget install StrawberryPerl.StrawberryPerl`. It installs `prove` as `prove.bat`, which is why
  the plugin starts that file.

## Commands

| Command | What it does |
| ------- | ------------ |
| Perl: Run File | Saves the current file and runs `perl <file>` in the terminal, from the file's folder. |
| Perl: Syntax Check | Saves the current file and runs `perl -c <file>` in the background. Errors appear in the editor. |
| Perl: Run Tests | Saves all files and runs `prove -lr t` in the terminal, in the project folder. |

**Where they appear.** Run File is available for `.pl` and `.t` files. It has a plugin toolbar
button, the key binding `ctrl+alt+n` in Perl documents, and an entry in the file, tab and editor
menus. Syntax Check is available for `.pl`, `.pm` and `.t` files and has a plugin toolbar button in
Perl documents. Run Tests needs a `t` folder in the project folder. It has a plugin toolbar button in
Perl documents and is in the folder menu of the file tree.

**Tests.** `prove -lr t` adds the project's `lib` folder to `@INC` and runs every `.t` file in `t`
and its subfolders.

**Problems.** Syntax Check shows messages such as
`syntax error at script.pl line 4, near "print"` as diagnostics in the file. A new run replaces the
previous results. In the terminal output of Run File and Run Tests, these messages, `die` and `warn`
locations, and Test::More failures such as `#   at t/basic.t line 5.` become links. Hold ⌘ (Ctrl
on Windows and Linux) and click to open the file at that line.

## Known limits

- `perl -c` runs `BEGIN` blocks and the code of the modules loaded with `use`, so checking a file
  can have side effects.
- Syntax Check runs from the file's folder without extra library paths. Modules of the project that
  are not installed, for example those in `lib`, are not found unless `PERL5LIB` includes their
  folder.
- Perl does not mark warnings differently from errors, so Syntax Check shows compile time warnings
  as errors too.
- Run File always uses `perl` from `PATH`. Environments set up by perlbrew or plenv apply only when
  Winc's environment includes them.
- In a remote project the commands run on the remote host, which needs Perl installed.
