# LaTeX

English · [简体中文](README.zh-CN.md)

Build LaTeX documents to PDF with `latexmk`, rebuild them whenever they change, and clean the
auxiliary files. This is a tool plugin: it adds commands to the command palette, the file, tab and
editor menus, and the plugin toolbar of `.tex` files. It has no key binding.

## Requirements

The commands start only `latexmk`, which runs the TeX engine and BibTeX or Biber as needed. Install
a TeX distribution that includes latexmk:

- **macOS:** MacTeX, for example `brew install --cask mactex-no-gui`. It includes latexmk.
- **Linux:** TeX Live from the distribution, for example
  `sudo apt install latexmk texlive-latex-extra` on Debian and Ubuntu. XeLaTeX needs
  `texlive-xetex` and LuaLaTeX needs `texlive-luatex`.
- **Windows:** TeX Live from tug.org/texlive, which includes latexmk and the Perl it needs, or
  MiKTeX. latexmk in MiKTeX needs Perl, for example `winget install StrawberryPerl.StrawberryPerl`.

## Commands

| Command | What it does |
| ------- | ------------ |
| LaTeX: Build PDF | Saves all files and runs `latexmk -<engine> -interaction=nonstopmode -file-line-error -synctex=1 <file>` in the background, in the file's folder. When it succeeds, the PDF opens in Winc. |
| LaTeX: Watch and Rebuild | Runs the same build with `-pvc -view=none` in the terminal. latexmk rebuilds the PDF whenever the document or a file it uses changes, for example when you save. Press Ctrl+C to stop. |
| LaTeX: Clean Auxiliary Files | Runs `latexmk -c <file>` in the background, which removes the auxiliary files latexmk generated, such as `.aux` and `.log`, and keeps the PDF. |

**Where they appear.** The commands are available for `.tex` files and are in the file, tab and
editor menus. A `.tex` file also shows two plugin toolbar buttons: Build PDF, which opens the PDF in
Winc when the build succeeds, and Watch and Rebuild.

**Watching.** Watch and Rebuild does not start a separate PDF viewer. Open the PDF in Winc, for
example with Build PDF. Winc reloads an open PDF when the file changes, so the preview follows each
rebuild.

**Problems.** With `-file-line-error`, TeX reports errors as `./main.tex:12: Undefined control
sequence.`. Build PDF shows these errors as diagnostics in the files. A new run replaces the
previous results. In the terminal output of Watch and Rebuild the same lines become links. Hold ⌘
(Ctrl on Windows and Linux) and click to open the file at that line.

## Settings

| Setting | Values | Default |
| ------- | ------ | ------- |
| TeX engine | pdfLaTeX, XeLaTeX, LuaLaTeX | pdfLaTeX |
| Output folder | A folder relative to the document that ends with `/`, such as `build/` | Empty |
| Auxiliary folder | A folder, such as `build/aux` | Empty |

XeLaTeX and LuaLaTeX handle Unicode text and system fonts. Use one of them for Chinese, Japanese or
Korean documents, for example with the `ctex` package.

The two folders are `$out_dir` and `$aux_dir` of latexmk and apply to all three commands. An empty
one leaves the folder to latexmk and its `latexmkrc`. Build PDF opens the PDF in the output folder.

## Language server

Language servers are off by default. When they are on, Winc uses this plugin for them even while the
plugin itself is off, and installs the plugin when it is needed.

**Language server.** Winc starts `texlab` for LaTeX files.

Winc shows the install command when a program is missing. A command of your own in the Winc settings
comes first.

## Known limits

- The commands build the current file. In a document split into several files, run them from the
  main file. `% !TEX root` comments are not followed.
- Warnings such as undefined references and overfull boxes are not shown as diagnostics, because
  TeX prints them without a file name. They are in the `.log` file.
- TeX wraps its output at 79 characters, so an error with a long path can be split over two lines
  and not be recognized.
- When the build fails, the PDF is not opened and the notification shows the end of the output.
- latexmk reads a `latexmkrc` or `.latexmkrc` file in the document's folder. Such a file is a Perl
  program that latexmk executes, so build only documents you trust.
- In a remote project the commands run on the remote host, which needs TeX installed.
