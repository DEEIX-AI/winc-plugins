# R

English · [简体中文](README.zh-CN.md)

Run R scripts, open the R console, restore renv dependencies and render R Markdown documents with
the R toolchain.

## Requirements

The plugin starts these programs:

| Program   | Used for                                              |
| --------- | ----------------------------------------------------- |
| `Rscript` | Run File, Install Dependencies, Render R Markdown     |
| `R`       | Open Console                                          |

Both come with R. Install R:

- **macOS:** the installer from cran.r-project.org, or `brew install r`.
- **Linux:** the distribution package, for example `sudo apt install r-base` on Debian and Ubuntu or
  `sudo dnf install R` on Fedora. CRAN also provides current packages for these distributions.
- **Windows:** the installer from cran.r-project.org, or `winget install RProject.R`. The installer
  does not add R to `PATH`. Add the `bin` folder of the installation, for example
  `C:\Program Files\R\R-4.5.0\bin`, to `PATH` so that `Rscript.exe` and `R.exe` can be found.

Install Dependencies needs the renv package and Render R Markdown needs the rmarkdown package and
pandoc. RStudio includes pandoc. Otherwise install it from pandoc.org or with the system package
manager. Install the R packages from the R console:

```r
install.packages(c("renv", "rmarkdown"))
```

## Commands

| Command | What it does |
| ------- | ------------ |
| R: Run File | Saves the current file and runs `Rscript <file>` in the terminal, from the file's folder. |
| R: Open Console | Starts the interactive R console in the terminal, in the project folder. |
| R: Install Dependencies | Saves all files and runs `Rscript -e "renv::restore()"` in the terminal, in the project folder. |
| R: Render R Markdown | Saves the current file and renders it with `rmarkdown::render` in the terminal, from the file's folder. |

**Where they appear.** Run File is available for `.R` files. It has a plugin toolbar button, the
key binding `ctrl+alt+n` in R documents, and an entry in the file, tab and editor menus. Render R
Markdown is available for `.Rmd` files. It has a plugin toolbar button and an entry in the file, tab
and editor menus. Install Dependencies
needs `renv.lock` in the project folder and is in the folder menu of the file tree. Open Console is
always available in the command palette. Without an open project it starts in the current file's
folder, or in the home folder when there is no current file.

**Render R Markdown.** The output format comes from the document's YAML header, for example
`html_document` or `pdf_document`, and the output file is written next to the document. The
terminal shows its name after `Output created:`. Quarto documents (`.qmd`) are not handled.

**Problems.** In the terminal output, parse errors such as `analysis.R:3:5: unexpected symbol`,
testthat results such as `── Failure (test-math.R:5:3): addition works ──` and knitr messages such
as `Quitting from lines 10-12 (report.Rmd)` become links. Hold ⌘ (Ctrl on Windows and Linux) and
click to open the file at that line.

## Known limits

- Rscript runs scripts non-interactively. `readline()` returns an empty string at once. Read input
  with `readLines("stdin", n = 1)` instead, or use Open Console and `source()` the script.
- Errors raised while a script runs name no line, because Rscript does not keep source references.
- Install Dependencies only restores a project that uses renv. Other dependency lists, such as a
  package `DESCRIPTION` file, are not read.
- Open Console uses the console of the R installation found on `PATH`, not R.app or RStudio.
- In a remote project the commands run on the remote host, which needs R installed.
