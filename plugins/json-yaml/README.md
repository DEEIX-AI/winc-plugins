# JSON & YAML

English · [简体中文](README.zh-CN.md)

Syntax and JSON Schema validation, formatting, completion and hover for JSON, JSONC and YAML files
through `vscode-json-language-server` and `yaml-language-server`.

## Requirements

Both language servers are npm packages and need **Node.js** (22.13 or later for
`yaml-language-server` 2.x):

| Platform | Install Node.js |
| -------- | --------------- |
| macOS    | `brew install node`, or the installer from nodejs.org |
| Linux    | Your distribution package manager, or the binaries from nodejs.org |
| Windows  | `winget install OpenJS.NodeJS.LTS`, or the installer from nodejs.org |

Install both servers with:

```sh
npm install -g vscode-langservers-extracted yaml-language-server
```

Winc shows this command when a server is missing.

## Language server

Language servers are off by default. When they are on, Winc uses this plugin for JSON, JSONC and
YAML files even while the plugin itself is off, and installs the plugin when it is needed. Winc
starts `vscode-json-language-server` for JSON and JSONC files and `yaml-language-server` for YAML
files. Settings under `lsp.servers` override the plugin defaults. A command of your own in the Winc
settings comes first.

## Formatting

Formatting follows the Winc Formatting settings. Set `format.onSave` to `false` to stop formatting
on save, add `json` or `yaml` to `format.onSaveExclude`, or set the `format.commands` entry for
`json` or `yaml` to `false` to turn off formatting for that language. The plugin does not turn on
format on save.

The `yaml.format.enable` server setting also turns off YAML formatting. `json.format.enable` has no
effect in Winc because the JSON server registers formatting statically; use `format.commands` for
JSON.

## JSON Schema

- **JSON and JSONC:** Add `"$schema": "<url or path>"` at the top level. The `file`, `http` and
  `https` schema protocols are supported.
- **YAML:** Use any of these forms:
  - `# $schema: <url or path>`
  - `# yaml-language-server: $schema=<url or path>`
  - `$schema: <url or path>` at the top level
  - Automatic matching through SchemaStore

## Known limits

- SchemaStore matching and remote `http` and `https` schemas need network access.
- In a remote project, Node.js and both language servers must be installed on the remote host.
