# Lua

English · [简体中文](README.zh-CN.md)

Run Lua files with Lua or LuaJIT, and build and install rocks with LuaRocks. The plugin also
provides the language server for Lua.

## Requirements

The plugin starts these programs:

| Program      | Platform        | Used for       |
| ------------ | --------------- | -------------- |
| `sh`         | macOS and Linux | Run File       |
| `powershell` | Windows         | Run File       |
| `lua`        | All             | Run File, through `sh` or `powershell` |
| `luajit`     | All             | Run File, through `sh` or `powershell` |
| `luarocks`   | All             | LuaRocks: Make |

`sh` and Windows PowerShell come with the system. Run File starts `lua` or `luajit` through them,
depending on the Interpreter setting. Install the interpreter you use:

- **macOS:** `brew install lua`, `brew install luajit`, and `brew install luarocks` for LuaRocks.
- **Linux:** the distribution packages, for example `sudo apt install lua5.4 luajit luarocks` on
  Debian and Ubuntu. Some distributions name the program `lua5.4`. The plugin starts `lua`, so make
  sure `lua` is on `PATH`, for example with `update-alternatives` or a symbolic link.
- **Windows:** the binaries from luabinaries.sourceforge.net, or a package manager such as Scoop
  (`scoop install lua luajit luarocks`). Make sure the programs are on `PATH` as `lua.exe`,
  `luajit.exe` and `luarocks.exe`.

LuaRocks is needed only for LuaRocks: Make.

## Commands

| Command | What it does |
| ------- | ------------ |
| Lua: Run File | Saves the current file and runs it with `lua` or `luajit` in the terminal, from the file's folder. |
| LuaRocks: Make | Saves all files and runs `luarocks make` in the terminal, in the project folder. |

**Where they appear.** Run File is available for `.lua` files. It has a button on the plugin
toolbar, the key binding `ctrl+alt+n` in Lua documents, and an entry in the file, tab and editor
menus. LuaRocks: Make needs a `.rockspec` file in the project folder and is in the folder menu of
the file tree. In such a project, Lua files also show a Build and Install with LuaRocks button for
it on the plugin toolbar.

**LuaRocks: Make** builds the rock described by the rockspec in the project folder and installs it
into the default LuaRocks tree.

**Problem locations.** In the terminal output, error messages such as
`lua: ./main.lua:3: attempt to call a nil value`, stack traceback lines, and C compiler errors from
LuaRocks builds become links. Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that
line.

## Settings

| Setting | Values | Default |
| ------- | ------ | ------- |
| Interpreter | Lua, LuaJIT | Lua |

The program Run File uses. LuaJIT implements Lua 5.1, so code that needs a newer Lua version fails
with it.

## Language server

Language servers are off by default. When they are on, Winc uses this plugin for them even while the
plugin itself is off, and installs the plugin when it is needed.

**Language server.** Winc starts `lua-language-server` for Lua files.

Winc shows the install command when a program is missing. A command of your own in the Winc settings
comes first.

## Known limits

- LuaRocks: Make stops with an error when the project folder contains more than one rockspec, since
  `luarocks make` then needs the file name.
- LuaRocks: Make installs into the system tree by default, which may need administrator rights. To
  install into your user tree instead, run `luarocks config local_by_default true` once.
- LuaRocks: Make may download the dependencies listed in the rockspec.
- Run File runs `.lua` files only. Luau files need a different runtime.
- In a remote project the commands run on the remote host, which needs Lua installed.
