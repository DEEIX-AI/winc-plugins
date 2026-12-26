# Fortran

English · [简体中文](README.zh-CN.md)

Compile and run single Fortran files with gfortran, show compiler errors and warnings in the editor,
and build, run and test projects that use the Fortran Package Manager (fpm).

## Requirements

The plugin starts `gfortran` and `fpm`, and `sh` (macOS and Linux) or `powershell` (Windows) for
Compile and Run File. fpm is needed only for the fpm commands.

| Platform | Install gfortran | Install fpm |
| -------- | ---------------- | ----------- |
| macOS    | `brew install gcc`, which provides `gfortran` | `brew tap fortran-lang/fortran`, then `brew install fpm` |
| Linux    | Debian and Ubuntu: `sudo apt install gfortran`. Fedora: `sudo dnf install gcc-gfortran` | `conda install -c conda-forge fpm`, or the binary from the fpm releases page on GitHub |
| Windows  | MinGW-w64 gfortran, for example through MSYS2: `pacman -S mingw-w64-ucrt-x86_64-gcc-fortran`. Add the `bin` folder to `PATH` | MSYS2: `pacman -S mingw-w64-ucrt-x86_64-fpm`, or `conda install -c conda-forge fpm` |

Compile Only needs GCC 11 or later for `-fdiagnostics-plain-output`. `gfortran` and `fpm` must be on
the `PATH` that Winc sees. On macOS, programs installed after Winc started are found after Winc
restarts.

## Commands

| Command                       | Where                      | Shown when                | What it does |
| ----------------------------- | -------------------------- | ------------------------- | ------------ |
| Fortran: Compile and Run File | Plugin toolbar button, file, tab and editor menus | Fortran files | Saves the file, compiles it with `gfortran -Wall -g` into the system temporary folder (`$TMPDIR/winc-fortran/<name>` or `%TEMP%\winc-fortran\<name>.exe`) and runs it in the terminal, where you can type input. The program runs in the folder of the source file. Module files (`.mod`) are written to the same temporary folder |
| Fortran: Compile Only         | File, tab and editor menus | Fortran files             | Saves the file and runs `gfortran -fdiagnostics-plain-output -Wall -c` in the background. It writes `<name>.o` and any `.mod` files next to the source. Errors and warnings appear in the editor |
| Fortran: fpm Build            | Plugin toolbar button in Fortran files, folder menu | Project has `fpm.toml`    | `fpm build` in the background. Compiler errors appear in the editor |
| Fortran: fpm Run              | Folder menu                | Project has `fpm.toml`    | `fpm run` in the terminal |
| Fortran: fpm Test             | Plugin toolbar button in Fortran files, folder menu | Project has `fpm.toml`    | `fpm test` in the terminal |

Fortran files are those ending in `.f90`, `.f95`, `.f03`, `.f08` (free form) and `.f`, `.for`,
`.ftn`, `.fpp` (fixed form), in either case. gfortran picks the source form from the extension and
runs the preprocessor for upper-case extensions such as `.F90`. The fpm commands run in the project
folder and save all files first.

Compile and Run File also has the key binding `ctrl+alt+n` in Fortran documents, except in
`.ftn` and `.fpp` files, which Winc opens as plain text.

**Problems.** Compile Only shows messages such as `main.f90:5:7: Error: Symbol 'y' at (1) has no
IMPLICIT type` as diagnostics with their severity. fpm Build shows the location lines that gfortran
prints, such as `src/demo.f90:7:12:`, as errors on that line. The message itself follows in the
output and in the failure notification. A new run replaces the previous results. In the terminal
output of the other commands, compiler locations, runtime errors such as `At line 4 of file main.f90`
and backtrace lines become links. Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at
that line.

## Known limits

- Compile and Run File compiles only the current file. Programs that use modules from other files
  need fpm or another build system.
- Compile and Run File uses one temporary executable per file name. Running two files with the same
  name at the same time from different folders replaces the first executable.
- fpm Build uses the compiler flags of fpm, which print each message on several lines and stop at
  the first error. Its diagnostics are therefore always errors and their text is the location line.
- fpm Run with several executables in the project lists them instead of running one. Run the one
  you want with `fpm run <name>` in the terminal.
- The project folder must contain `fpm.toml`. fpm projects in subfolders are not detected.
- In a remote project the commands run on the remote host, which needs gfortran and fpm installed.
