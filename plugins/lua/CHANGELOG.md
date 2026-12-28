# Changelog

## 1.2.1

- List this plugin under `languages` in the Winc plugin catalog.

## 1.2.0

- Provide the Lua language server.
- Requires Winc 0.4.0 or later.

## 1.1.3

- Remove a wrong statement about formatters from the README.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Plugin toolbar button for LuaRocks: Make in Lua files of projects with a `.rockspec` file, next to
  Run File.

## 1.0.0

- First release.
- Run File with Lua or LuaJIT, chosen in the settings, with links for errors and stack tracebacks
  in the terminal.
- LuaRocks: Make for projects with a rockspec.
