# Changelog

## 1.1.3

- List this plugin under `tools` in the Winc plugin catalog.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Plugin toolbar button for MPI Compile and Run in C and C++ files.
- Command and menu titles no longer end with an ellipsis.

## 1.0.0

- MPI Compile and Run compiles the current C or C++ file with `mpicc` or `mpicxx` and runs it with `mpirun` or `mpiexec`.
- MPI Run Executable runs an existing MPI program.
- Number of processes setting, remembered per project, and an option to pass `--oversubscribe` to Open MPI.
- English and Simplified Chinese interface text.
