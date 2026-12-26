# Lua

[English](README.md) · 简体中文

使用 Lua 或 LuaJIT 运行 Lua 文件，并使用 LuaRocks 构建与安装 rock。本插件还提供 Lua 的语言服务器。

## 所需程序

本插件会启动以下程序：

| 程序         | 系统            | 用途                    |
| ------------ | --------------- | ----------------------- |
| `sh`         | macOS 与 Linux  | 运行文件                |
| `powershell` | Windows         | 运行文件                |
| `lua`        | 全部            | 运行文件，经由 `sh` 或 `powershell` 启动 |
| `luajit`     | 全部            | 运行文件，经由 `sh` 或 `powershell` 启动 |
| `luarocks`   | 全部            | LuaRocks：构建并安装    |

`sh` 与 Windows PowerShell 随系统提供。「运行文件」通过它们按「解释器」设置启动 `lua` 或 `luajit`。请安装
所用的解释器：

- **macOS：** 执行 `brew install lua`、`brew install luajit`，LuaRocks 请执行 `brew install luarocks`。
- **Linux：** 使用发行版的软件包，例如在 Debian 与 Ubuntu 上执行 `sudo apt install lua5.4 luajit luarocks`。
  部分发行版将程序命名为 `lua5.4`。本插件启动 `lua`，因此请确保 `PATH` 中存在 `lua`，例如使用
  `update-alternatives` 或符号链接。
- **Windows：** 使用 luabinaries.sourceforge.net 提供的二进制文件，或使用 Scoop 等软件包管理工具
  （`scoop install lua luajit luarocks`）。请确保这些程序以 `lua.exe`、`luajit.exe` 与 `luarocks.exe` 的名称
  位于 `PATH` 中。

只有「LuaRocks：构建并安装」需要 LuaRocks。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Lua：运行文件 | 保存当前文件，在终端中从文件所在目录以 `lua` 或 `luajit` 运行该文件。 |
| LuaRocks：构建并安装 | 保存全部文件，在终端中于项目目录执行 `luarocks make`。 |

**可用范围。** 「运行文件」适用于 `.lua` 文件，提供插件栏按钮、Lua 文档中的快捷键 `ctrl+alt+n`，以及文件、
标签与编辑区右键菜单中的菜单项。「LuaRocks：构建并安装」要求项目目录中存在 `.rockspec` 文件，位于文件树的
目录右键菜单中。在这样的项目中，Lua 文件的插件栏上还显示「使用 LuaRocks 构建并安装」按钮。

**LuaRocks：构建并安装** 按项目目录中的 rockspec 构建 rock，并将其安装到 LuaRocks 的默认目录树中。

**问题位置。** 在终端输出中，形如 `lua: ./main.lua:3: attempt to call a nil value` 的错误信息、调用栈回溯行，
以及 LuaRocks 构建时的 C 编译错误会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件并跳转到
该行。

## 设置

| 设置 | 取值 | 默认值 |
| ---- | ---- | ------ |
| 解释器 | Lua、LuaJIT | Lua |

「运行文件」使用的程序。LuaJIT 实现的是 Lua 5.1，因此需要更高 Lua 版本的代码在 LuaJIT 下会出错。

## 语言服务器

语言服务器默认关闭。开启后，即使本插件处于关闭状态，Winc 也会使用其中的声明，并在需要时自动安装本插件。

**语言服务器。** 为 Lua 文件启动 `lua-language-server`。

缺少程序时，Winc 会显示安装命令。Winc 设置中自行填写的命令优先。

## 已知限制

- 项目目录中含有多个 rockspec 时，`luarocks make` 需要指定文件名，「LuaRocks：构建并安装」会报错停止。
- 「LuaRocks：构建并安装」默认安装到系统目录树，可能需要管理员权限。如需改为安装到用户目录树，请执行一次
  `luarocks config local_by_default true`。
- 「LuaRocks：构建并安装」可能会下载 rockspec 中列出的依赖。
- 「运行文件」只运行 `.lua` 文件。Luau 文件需要其他运行时。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 Lua。
