# Changelog

## 1.1.5

- List this plugin under `languages`, `snippets` in the Winc plugin catalog.

## 1.1.4

- Remove a wrong statement about language servers and formatters from the README.

## 1.1.3

- The method snippet offers a list for the visibility and the exception class snippet for the
  superclass.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Run File with Arguments passes program arguments to `main` and can remember them per project.
- Open File in JShell and Start JShell.
- Toolbar button for Compile File.
- 34 new snippets, 37 in total, including JUnit 5 tests, streams, records and loggers.

## 1.0.0

- First release.
- Run File with the java source launcher, with a tab bar button and `ctrl+alt+n`.
- Compile File with javac into the temporary folder, with errors and warnings in the editor.
- Snippets for a main method, a class and a record.
