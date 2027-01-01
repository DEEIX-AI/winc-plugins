# JSON 与 YAML

[English](README.md) · 简体中文

使用 `vscode-json-language-server` 与 `yaml-language-server` 为 JSON、JSONC 和 YAML 文件提供语法与 JSON Schema 校验、格式化、补全与悬停提示。

## 所需程序

两个语言服务器都是 npm 包，需要 **Node.js**（`yaml-language-server` 2.x 需要 22.13 或更高版本）：

| 系统    | 安装 Node.js |
| ------- | ------------ |
| macOS   | `brew install node`，或使用 nodejs.org 的安装程序 |
| Linux   | 使用发行版的软件包管理器，或使用 nodejs.org 的二进制文件 |
| Windows | `winget install OpenJS.NodeJS.LTS`，或使用 nodejs.org 的安装程序 |

使用以下命令安装两个语言服务器：

```sh
npm install -g vscode-langservers-extracted yaml-language-server
```

缺少服务器时，Winc 会显示此命令。

## 语言服务器

语言服务器默认关闭。开启后，即使本插件处于关闭状态，Winc 也会将其用于 JSON、JSONC 和 YAML 文件，并在需要时自动安装本插件。Winc 为 JSON 和 JSONC 文件启动 `vscode-json-language-server`，为 YAML 文件启动 `yaml-language-server`。`lsp.servers` 中的设置会覆盖插件的默认值。Winc 设置中自行填写的命令优先。

## 格式化

格式化受 Winc 的格式化设置控制。将 `format.onSave` 设为 `false` 可停止保存时格式化；将 `json` 或
`yaml` 加入 `format.onSaveExclude` 可跳过保存时的格式化；将 `format.commands` 中 `json` 或 `yaml`
设为 `false` 可关闭该语言的格式化。本插件不会开启保存时格式化。

`yaml.format.enable` 语言服务器设置也可关闭 YAML 格式化。`json.format.enable` 在 Winc 中不起作用，
因为 JSON 服务器以静态方式声明格式化能力；JSON 请使用 `format.commands`。

## JSON Schema

- **JSON 与 JSONC：** 在文件顶层添加 `"$schema": "<URL 或路径>"`。支持 `file`、`http` 和 `https` 协议的 schema。
- **YAML：** 可使用以下写法：
  - `# $schema: <URL 或路径>`
  - `# yaml-language-server: $schema=<URL 或路径>`
  - 顶层的 `$schema: <URL 或路径>`
  - 通过 SchemaStore 自动匹配

## 已知限制

- SchemaStore 匹配以及远程 `http`、`https` schema 需要网络连接。
- 在远程项目中，远程主机上须安装 Node.js 和两个语言服务器。
