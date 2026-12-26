# JavaScript & TypeScript

[English](README.md) · 简体中文

以 Node.js 运行 JavaScript 与 TypeScript 文件及测试，以项目所用的包管理器（按锁文件在 npm、pnpm、Yarn 与 Bun
中选用）运行项目脚本，以 `tsc` 进行类型检查，以 ESLint 检查代码，以 Prettier 格式化，并提供常用代码片段。本插件
还提供 JavaScript、TypeScript 与 Vue 的语言服务器，以及 Node.js 的调试器。

## 所需程序

本插件会启动以下程序：

| 程序         | 系统           | 用途 |
| ------------ | -------------- | ---- |
| `node`       | 全部           | 运行文件、测试、类型检查以及 ESLint 与 Prettier 命令，选择 Node 版本 |
| `npm`        | macOS 与 Linux | 没有其他锁文件的项目中的包管理命令 |
| `npm.cmd`    | Windows        | 没有其他锁文件的项目中的包管理命令 |
| `pnpm`       | 全部           | 含有 `pnpm-lock.yaml` 的项目中的包管理命令 |
| `yarn`       | 全部           | 含有 `yarn.lock` 的项目中的包管理命令 |
| `bun`        | 全部           | 含有 `bun.lock` 或 `bun.lockb` 的项目中的包管理命令 |
| `sh`         | macOS 与 Linux | 选择包管理器 |
| `powershell` | Windows        | 选择包管理器 |

在 Windows 上，包管理命令启动 `PATH` 中的 `pnpm.exe` 或 `pnpm.cmd`、`yarn.exe` 或 `yarn.cmd`、`bun.exe` 或
`bun.cmd`，因此 `.cmd` 权限覆盖 npm 与 Corepack 安装的启动脚本。只有使用 pnpm、Yarn 或 Bun 的项目才需要安装相应程序。

Node.js 自带 npm。Node.js 的安装方式如下：

- **macOS：** 执行 `brew install node`，或使用 nodejs.org 提供的安装程序。
- **Linux：** 使用发行版的软件包，例如执行 `sudo apt install nodejs npm`，或使用 nodejs.org 提供的二进制文件。
  发行版的软件包往往低于运行 TypeScript 文件所需的 Node 22.6。
- **Windows：** 使用 nodejs.org 提供的安装程序，或执行 `winget install OpenJS.NodeJS.LTS`。

其他包管理器只在项目使用时才需要安装：

- **pnpm：** 执行 `npm install --global pnpm` 或 `corepack enable pnpm`，在 macOS 上也可以执行 `brew install pnpm`。
- **Yarn：** 执行 `corepack enable yarn`（Node.js 24 及更早的版本自带 Corepack），或执行 `npm install --global yarn`。
- **Bun：** 在 macOS 上执行 `brew install oven-sh/bun/bun`，在 macOS 与 Linux 上也可以使用 bun.sh 提供的安装脚本，
  在 Windows 上执行 `winget install Oven-sh.Bun`。

### npm 包中的工具

TypeScript、ESLint、Prettier、Vitest、Jest、tsx 与 ts-node 均为 npm 包。使用它们的命令以 `node` 运行包自身的程序，
先在命令运行目录及其各级上级目录的 `node_modules` 中查找该包，再在 `PATH` 中各目录旁的全局 npm 目录中查找，例如
`/opt/homebrew/lib/node_modules` 或 `%APPDATA%\npm\node_modules`。这些命令从不下载任何内容。请安装项目所用的工具，例如：

```sh
npm install --save-dev typescript eslint prettier vitest
```

找不到所需的包时，命令显示 `eslint is not installed in this project or globally.` 这类提示后停止。

## 命令

| 命令 | 位置 | 作用 |
| ---- | ---- | ---- |
| JavaScript：运行文件 | 插件栏按钮，`ctrl+alt+n`，文件、标签与编辑区菜单 | 保存文件，在终端中从文件所在目录以 Node.js 运行。TypeScript 文件按「TypeScript 运行程序」设置运行 |
| JavaScript：带参数运行文件 | 文件、标签与编辑区菜单 | 询问程序参数（可按项目记住），并以这些参数运行文件 |
| JavaScript：测试当前文件 | 插件栏按钮，文件、标签与编辑区菜单 | 保存全部文件，以 Vitest、Jest 或 `node --test` 运行当前文件中的测试 |
| JavaScript：运行光标处的测试 | 编辑区菜单 | 只运行光标所在行或其上方最近的 `test`、`it` 或 `describe` 调用 |
| JavaScript：以 ESLint 检查文件 | 插件栏按钮，文件、标签与编辑区菜单 | 在后台以 ESLint 检查当前文件，并在编辑器中显示问题 |
| JavaScript：以 ESLint 检查项目 | 目录菜单 | 在后台执行 `eslint .`，并在编辑器中显示问题 |
| JavaScript：以 ESLint 修复项目 | 目录菜单 | 执行 `eslint --fix .`，并显示剩余的问题 |
| JavaScript：以 Prettier 格式化文件 | 标签与编辑区菜单 | 以 Prettier 格式化当前文档的文本并替换原文，可一步撤销 |
| TypeScript：类型检查 | 目录菜单 | 在后台执行 `tsc --noEmit --pretty false`，并在编辑器中显示错误 |
| JavaScript：安装依赖 | 目录菜单 | 执行 `npm install`、`pnpm install`、`yarn install` 或 `bun install` |
| JavaScript：测试 | 目录菜单 | 运行 `test` 脚本：`npm test`、`pnpm test`、`yarn test` 或 `bun run test` |
| JavaScript：启动 | 目录菜单 | 运行 `start` 脚本：`npm start`、`pnpm start`、`yarn start` 或 `bun run start` |
| JavaScript：构建 | 目录菜单 | 执行 `npm run build`、`pnpm run build`、`yarn run build` 或 `bun run build` |
| JavaScript：运行脚本 | 目录菜单 | 询问脚本名称，然后执行 `<包管理器> run <脚本>` |
| JavaScript：使用 Node 版本 | 状态栏的 Node 图标 | 在此项目中使用所选的 Node 版本 |

所有命令也都在命令面板中。在 JavaScript、TypeScript 与 TSX 文档中，插件栏显示「运行文件」「测试当前文件」，项目含有
ESLint 配置时还显示「以 ESLint 检查文件」。在 JavaScript 与
TypeScript 文档中，快捷键 `ctrl+alt+n` 运行「运行文件」。

**可用范围。** 「运行文件」适用于 `.js`、`.mjs`、`.cjs`、`.ts`、`.mts` 与 `.cts` 文件，TypeScript 运行程序为 tsx 或
ts-node 时也适用于 `.tsx` 文件。测试与代码检查命令适用于上述文件以及 `.jsx` 文件。包管理命令要求项目目录中存在
`package.json`，类型检查要求存在 `tsconfig.json`，ESLint 命令要求存在 `eslint.config.js` 或 `.eslintrc.json` 等 ESLint
配置文件。「以 Prettier 格式化文件」适用于 JavaScript、TypeScript、JSON、CSS、SCSS、Less、HTML、Markdown、YAML、Vue
与 GraphQL 文档。

**参数与脚本。** 程序参数与脚本名称按项目记住。选择命令时按住 ⌥（Windows 与 Linux 上为 Alt）即可修改。参数以空格
分隔，不解析引号。

## 设置

| 设置 | 默认值 | 作用 |
| ---- | ------ | ---- |
| TypeScript 运行程序 | `node` | `node` 以 `node --experimental-strip-types` 运行 `.ts`、`.mts` 与 `.cts` 文件。`tsx` 与 `ts-node` 以相应的包运行，还可以运行 `.tsx` 文件 |
| 测试运行器 | 自动 | 选择自动时，项目的 `node_modules` 中有 `vitest` 则使用 Vitest，否则有 `jest` 则使用 Jest，否则使用 `node --test`。也可以固定选用其中一种 |
| 保存时检查 | 关闭 | 每次保存 JavaScript 或 TypeScript 文件后运行「以 ESLint 检查文件」 |

## Node 版本

在含有 `package.json` 的项目中打开 JavaScript 或 TypeScript 文件，点击状态栏的 Node 图标。列表包含 nvm、nvm-windows、fnm
与 Volta 的版本，以及 `PATH` 中的 `node`。

本插件的命令按顺序使用：

1. 为项目选择的版本。
2. 最近的 `.nvmrc` 或 `.node-version` 写明的已安装版本，例如 `16` 或 `v16.20.2`。
3. `PATH` 中的 `node`。

选择「自动」可取消选择。选择保存在 `~/.local/state/winc-plugins/node-versions.json`（Windows 上为
`%LOCALAPPDATA%\winc-plugins\node-versions.json`），不写入项目。

## 测试

「测试当前文件」与「运行光标处的测试」从文件上方最近的 `package.json` 所在目录运行，以便测试运行器找到其配置：

| 运行器 | 当前文件 | 光标处 |
| ------ | -------- | ------ |
| Vitest | `vitest run <文件>` | `vitest run <文件> -t <名称>` |
| Jest | `jest --runTestsByPath <文件>` | `jest --runTestsByPath <文件> -t <名称>` |
| `node --test` | `node --test <文件>` | `node --test --test-name-pattern=<名称> <文件>` |

「运行光标处的测试」从光标所在行或其上方最近的、以 `test(`、`it(` 或 `describe(` 开头的行读取名称，也识别
`it.only(` 等带修饰的写法。名称须为普通的字符串字面量。名称中的特殊字符会被转义，因此按字面匹配。对于 `describe`
调用，其中的全部测试都会运行。命令会先显示所执行的命令行，例如
`> node --test "--test-name-pattern=adds 1\+1" src/math.test.js`。

## TypeScript 文件

「TypeScript 运行程序」为 `node` 时，「运行文件」以 `--experimental-strip-types` 将 `.ts`、`.mts` 与 `.cts` 文件交给
Node.js，由其去除类型注解后运行。Node.js 22.6 起可用。自 23.6 起（22 系列自 22.18 起）无须该选项，该选项也不再
产生其他作用。此模式有以下限制：

- 只能运行可以直接去除的语法。`enum`、含有代码的 `namespace`、构造函数中的参数属性以及
  `import x = require()` 会以 `ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX` 报错退出。
- 不检查类型，请使用类型检查。
- 不读取 `tsconfig.json`，因此 `paths` 别名等编译选项不起作用。
- 导入时须写出带扩展名的文件名，例如 `import { f } from "./util.ts"`。只导入类型时须使用 `import type`。
- 无法运行 `.tsx` 文件。
- 不处理 `node_modules` 中的文件。

选择 tsx 或 ts-node 即可运行全部 TypeScript 语法以及 `.tsx` 文件。命令会先显示所执行的命令行，其中包含 tsx 或 ts-node 程序的完整路径。

## 类型检查、ESLint 与 Prettier

**类型检查。** 形如 `src/app.ts(3,7): error TS2322: Type 'string' is not assignable to type 'number'.` 的错误作为诊断显示在相应文件中。`tsc` 读取项目目录中的
`tsconfig.json`。

**ESLint。** ESLint 命令以 JSON 报告格式运行 ESLint，并将每条消息输出为 `文件:行:列: 严重程度: 消息 [规则]`，
因此错误与警告显示在编辑器中，规则名称作为问题代码。支持 ESLint 8 及更高版本。

**Prettier。** 「以 Prettier 格式化文件」以 `--stdin-filepath <文件>` 将编辑器中的文本交给 Prettier，因此 Prettier
使用项目的配置与 `.prettierignore`，文档也无须先保存。Prettier 出错时（例如遇到语法错误），文档不被修改，并以通知显示
错误。

## 包管理器

包管理命令按以下顺序查看项目目录中的锁文件：

1. `pnpm-lock.yaml`：使用 pnpm。
2. `yarn.lock`：使用 Yarn。
3. `bun.lock` 或 `bun.lockb`：使用 Bun。
4. 以上均不存在时使用 npm，与含有 `package-lock.json` 或没有锁文件的项目相同。

所选程序未安装时，命令显示 `pnpm-lock.yaml found, but pnpm is not on PATH.` 这类提示后停止。使用 Bun 时执行
`bun run test` 与 `bun run start`，因此运行的是 `package.json` 中的脚本，而不是 Bun 自带的测试运行器。`bun test`
由 Bun 插件提供。包管理命令先保存全部文件，再在终端中从项目目录运行，并先显示所执行的命令，例如 `> pnpm run build`。

## 问题位置

在「运行文件」、测试命令与包管理命令的终端输出中，形如 `at main (/home/me/app/index.js:3:9)` 的调用栈行以及形如
`❯ src/math.test.ts:4:33` 的 Vitest 位置会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件并跳转到该行。

## 代码片段

输入前缀后在补全列表中选择片段，或在命令面板中使用「插入代码片段」。JavaScript 提供 38 个片段，TypeScript 提供 40 个，TSX
文档同时提供 TypeScript 与 React 片段。

| 分组 | 前缀 |
| ---- | ---- |
| JavaScript 与 TypeScript 通用 | `imp`、`impd`、`fn`、`afn`、`af`、`aaf`、`forof`、`fori`、`switch`、`try`、`tryf`、`promise`、`pall`、`fetchj`、`map`、`filter`、`reduce`、`dob`、`clg`、`clv`、`st`、`sleep`、`ael`、`readf`、`exr`、`desc`、`it`、`exp` |
| 仅 JavaScript | `class`、`req`、`mexp`、`jsdoc`、`rfc` |
| 仅 TypeScript | `intf`、`type`、`union`、`enum`、`asconst`、`tfn`、`tafn`、`gfn`、`guard`、`sat`、`class`、`never`，以及 TSX 中带类型属性的 `rfc` |
| React（JavaScript 与 TSX） | `us`、`ue`、`uref`、`umemo`、`ucb` |

`desc`、`it` 与 `exp` 使用 Vitest 与 Jest 共有的 `describe`、`it` 与 `expect`。

## 语言服务器与调试器

语言服务器与调试默认关闭。开启后，即使本插件处于关闭状态，Winc 也会使用其中的声明，并在需要时自动安装本插件。

**语言服务器。** 为 JavaScript 与 TypeScript 文件启动 `typescript-language-server`，使用 TypeScript 7 时启动
`tsc --lsp`，为 Vue 文件启动 `vue-language-server`。Vue 的脚本功能还需要 `typescript-language-server`。可另外
添加 Oxlint 作为第二个服务器。

**调试器。** 启动 js-debug，调试当前 JavaScript 或 TypeScript 文件，或 `.winc/run.json` 中类型为 `node` 的配置。

缺少程序时，Winc 会显示安装命令。Winc 设置中自行填写的命令优先。

## 已知限制

- `PATH` 中须有 `node`，由它启动所选的版本。
- 选择不影响终端、运行配置与其他插件。
- 不解析 `.nvmrc` 中 `lts/*` 这类名称。
- 本插件不下载 Node.js。
- 无法在菜单中列出项目脚本。test、start 与 build 以外的脚本请使用「运行脚本」。
- 只在项目目录中查找锁文件。打开的目录是某个工作区中的一个包、锁文件位于上级目录时，包管理命令使用 npm。
- 不读取 `package.json` 中的 `packageManager` 字段，由锁文件决定。
- Yarn Plug'n'Play 项目没有 `node_modules`，使用 npm 包的命令在该类项目中找不到这些包，请在终端中以 `yarn` 运行相应工具。
- 只有后台命令（类型检查与 ESLint 命令）的问题会列在编辑器中，终端命令只将位置转为链接。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 Node.js。
