# JavaScript & TypeScript

English · [简体中文](README.zh-CN.md)

Run JavaScript and TypeScript files and tests, run package scripts with the package manager the
project uses (npm, pnpm, Yarn or Bun, chosen from the lockfile), type check with `tsc`, lint with
ESLint, format with Prettier, and insert common snippets. The plugin also provides the language
servers for JavaScript, TypeScript and Vue, and the debugger for Node.js.

## Requirements

The plugin starts these programs:

| Program      | Platform        | Used for |
| ------------ | --------------- | -------- |
| `node`       | All             | Run File, tests, Type Check, ESLint and Prettier commands, and choosing the Node version |
| `npm`        | macOS and Linux | Package commands in projects without another lockfile |
| `npm.cmd`    | Windows         | Package commands in projects without another lockfile |
| `pnpm`       | All             | Package commands in projects with `pnpm-lock.yaml` |
| `yarn`       | All             | Package commands in projects with `yarn.lock` |
| `bun`        | All             | Package commands in projects with `bun.lock` or `bun.lockb` |
| `sh`         | macOS and Linux | Chooses the package manager |
| `powershell` | Windows         | Chooses the package manager |

On Windows the package commands start `pnpm.exe` or `pnpm.cmd`, `yarn.exe` or `yarn.cmd`, and
`bun.exe` or `bun.cmd`, whichever is on `PATH`, so the `.cmd` permissions cover the shims that npm
and Corepack install. pnpm, Yarn and Bun are only needed in projects that use them.

Node.js includes npm. Install Node.js:

- **macOS:** `brew install node`, or the installer from nodejs.org.
- **Linux:** the distribution package, for example `sudo apt install nodejs npm`, or the binaries
  from nodejs.org. Distribution packages are often older than Node 22.6, which TypeScript files
  need.
- **Windows:** the installer from nodejs.org, or `winget install OpenJS.NodeJS.LTS`.

Install the other package managers only if your projects use them:

- **pnpm:** `npm install --global pnpm`, `corepack enable pnpm`, or `brew install pnpm` on macOS.
- **Yarn:** `corepack enable yarn` (Node.js includes Corepack up to version 24), or
  `npm install --global yarn`.
- **Bun:** `brew install oven-sh/bun/bun` on macOS, the install script from bun.sh on macOS and
  Linux, or `winget install Oven-sh.Bun` on Windows.

### Tools from npm packages

TypeScript, ESLint, Prettier, Vitest, Jest, tsx and ts-node are npm packages. The commands that use
them run the package's own program with `node`. They look for the package in `node_modules` of the
folder they run in and every folder above it, then in the global npm folders next to the folders on
`PATH`, such as `/opt/homebrew/lib/node_modules` or `%APPDATA%\npm\node_modules`. They never
download anything. Install what your project uses, for example:

```sh
npm install --save-dev typescript eslint prettier vitest
```

If a package is missing, the command stops with a message such as
`eslint is not installed in this project or globally.`

## Commands

| Command | Where | What it does |
| ------- | ----- | ------------ |
| JavaScript: Run File | Toolbar button, `ctrl+alt+n`, file, tab and editor menus | Saves the file and runs it with Node.js in the terminal, from the file's folder. TypeScript files run with the TypeScript runner setting |
| JavaScript: Run File with Arguments | File, tab and editor menus | Asks for program arguments, which can be remembered per project, and runs the file with them |
| JavaScript: Test Current File | Toolbar button, file, tab and editor menus | Saves all files and runs the tests in the current file with Vitest, Jest or `node --test` |
| JavaScript: Run Test at Cursor | Editor menu | Runs only the nearest `test`, `it` or `describe` call at or above the cursor |
| JavaScript: Lint File with ESLint | Toolbar button, file, tab and editor menus | Runs ESLint on the current file in the background and shows the problems in the editor |
| JavaScript: Lint Project with ESLint | Folder menu | Runs `eslint .` in the background and shows the problems in the editor |
| JavaScript: Fix Project with ESLint | Folder menu | Runs `eslint --fix .` and shows the problems that remain |
| JavaScript: Format File with Prettier | Tab and editor menus | Formats the text of the current document with Prettier and replaces it, as one undo step |
| TypeScript: Type Check | Folder menu | Runs `tsc --noEmit --pretty false` in the background and shows the errors in the editor |
| JavaScript: Install Dependencies | Folder menu | Runs `npm install`, `pnpm install`, `yarn install` or `bun install` |
| JavaScript: Test | Folder menu | Runs the `test` script: `npm test`, `pnpm test`, `yarn test` or `bun run test` |
| JavaScript: Start | Folder menu | Runs the `start` script: `npm start`, `pnpm start`, `yarn start` or `bun run start` |
| JavaScript: Build | Folder menu | Runs `npm run build`, `pnpm run build`, `yarn run build` or `bun run build` |
| JavaScript: Run Script | Folder menu | Asks for a script name and runs `<package manager> run <script>` |
| JavaScript: Use Node Version | Node icon in the status bar | Uses the chosen Node version in this project |

All commands are also in the command palette. The plugin toolbar shows Run File, Test Current File
and, when the project has an ESLint configuration, Lint File with ESLint in JavaScript, TypeScript
and TSX documents. `ctrl+alt+n` runs Run File in JavaScript and TypeScript documents.

**Where they appear.** Run File is available for `.js`, `.mjs`, `.cjs`, `.ts`, `.mts` and `.cts`
files, and for `.tsx` files when the TypeScript runner is tsx or ts-node. The test and lint commands
are available for these files and `.jsx` files. The package commands need `package.json` in the
project folder, Type Check needs `tsconfig.json`, and the ESLint commands need an ESLint
configuration file such as `eslint.config.js` or `.eslintrc.json`. Format File with Prettier is
available in JavaScript, TypeScript, JSON, CSS, SCSS, Less, HTML, Markdown, YAML, Vue and GraphQL
documents.

**Arguments and scripts.** The program arguments and the script name are remembered for the
project. Hold ⌥ (Alt on Windows and Linux) while choosing the command to change them. Arguments
are separated by spaces, and quotes are not interpreted.

## Settings

| Setting | Default | Effect |
| ------- | ------- | ------ |
| TypeScript runner | `node` | `node` runs `.ts`, `.mts` and `.cts` files with `node --experimental-strip-types`. `tsx` and `ts-node` run them with that package, which also runs `.tsx` files |
| Test runner | Automatic | Automatic uses Vitest when `vitest` is in the project's `node_modules`, else Jest when `jest` is, else `node --test`. Choose one to always use it |
| Lint on save | Off | Runs Lint File with ESLint after each JavaScript or TypeScript file is saved |

## Node version

Open a JavaScript or TypeScript file in a project with `package.json` and click the Node icon in
the status bar. The list shows nvm, nvm-windows, fnm and Volta versions and `node` on `PATH`.

The commands of this plugin use the first match:

1. The version chosen for the project.
2. The installed version named in the nearest `.nvmrc` or `.node-version`, such as `16` or `v16.20.2`.
3. `node` on `PATH`.

Choose Automatic to remove the choice. It is stored in
`~/.local/state/winc-plugins/node-versions.json`
(`%LOCALAPPDATA%\winc-plugins\node-versions.json` on Windows), not in the project.

## Tests

Test Current File and Run Test at Cursor run from the folder of the nearest `package.json` above
the file, so the runner finds its configuration:

| Runner | Current file | At cursor |
| ------ | ------------ | --------- |
| Vitest | `vitest run <file>` | `vitest run <file> -t <name>` |
| Jest | `jest --runTestsByPath <file>` | `jest --runTestsByPath <file> -t <name>` |
| `node --test` | `node --test <file>` | `node --test --test-name-pattern=<name> <file>` |

Run Test at Cursor reads the name from the nearest line at or above the cursor that starts with
`test(`, `it(` or `describe(`, also with modifiers such as `it.only(`. The name must be a plain
string literal. Special characters in the name are escaped, so the name matches literally. For a
`describe` call all its tests run. The command prints the command line it runs, for example
`> node --test "--test-name-pattern=adds 1\+1" src/math.test.js`.

## TypeScript files

With the TypeScript runner set to `node`, Run File passes `.ts`, `.mts` and `.cts` files to
Node.js with `--experimental-strip-types`. Node.js removes the type annotations and runs the code.
This works from Node.js 22.6. From 23.6, and 22.18 in the 22 line, the flag is no longer needed and
has no further effect. Limits of this mode:

- Only syntax that can be erased runs. `enum`, `namespace` with code, parameter properties in
  constructors and `import x = require()` stop with `ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX`.
- Types are not checked. Use Type Check for that.
- `tsconfig.json` is ignored, so `paths` aliases and other compiler options have no effect.
- Imports must name the file with its extension, for example `import { f } from "./util.ts"`.
  Imports of types only need `import type`.
- `.tsx` files cannot run.
- Files inside `node_modules` are not processed.

Choose tsx or ts-node to run all TypeScript syntax and `.tsx` files. The command prints the command
line it runs, with the full path of the tsx or ts-node program.

## Type Check, ESLint and Prettier

**Type Check.** Errors such as `src/app.ts(3,7): error TS2322: Type 'string' is not assignable to type 'number'.` appear as diagnostics in the
files. `tsc` reads `tsconfig.json` in the project folder.

**ESLint.** The ESLint commands run ESLint with its JSON report and show each message as
`file:line:column: severity: message [rule]`, so errors and warnings appear in the editor with the
rule name as the problem code. ESLint 8 and later are supported.

**Prettier.** Format File with Prettier sends the editor's text to Prettier with
`--stdin-filepath <file>`, so Prettier uses the project's configuration and `.prettierignore`,
and the document does not need to be saved. If Prettier fails, for example on a syntax error, the
document is not changed and a notification shows the error.

## Package managers

The package commands look at the lockfile in the project folder, in this order:

1. `pnpm-lock.yaml`: pnpm.
2. `yarn.lock`: Yarn.
3. `bun.lock` or `bun.lockb`: Bun.
4. Otherwise npm, the same as in projects with `package-lock.json` or no lockfile.

If the chosen program is not installed, the command stops with a message such as
`pnpm-lock.yaml found, but pnpm is not on PATH.` Bun runs `bun run test` and `bun run start`, so
the scripts in `package.json` run, not Bun's own test runner. The Bun plugin offers `bun test`. The
package commands save all files first, run in the terminal from the project folder and print the
command they run, for example `> pnpm run build`.

## Problem locations

In the terminal output of Run File, the test commands and the package commands, stack frames such
as `at main (/home/me/app/index.js:3:9)` and Vitest locations such as `❯ src/math.test.ts:4:33`
become links. Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that line.

## Snippets

Type a prefix and choose the snippet from the completion list, or use Insert Snippet in the command palette. JavaScript
has 38 snippets, TypeScript 40, and TSX documents get the TypeScript and React snippets.

| Group | Prefixes |
| ----- | -------- |
| JavaScript and TypeScript | `imp`, `impd`, `fn`, `afn`, `af`, `aaf`, `forof`, `fori`, `switch`, `try`, `tryf`, `promise`, `pall`, `fetchj`, `map`, `filter`, `reduce`, `dob`, `clg`, `clv`, `st`, `sleep`, `ael`, `readf`, `exr`, `desc`, `it`, `exp` |
| JavaScript only | `class`, `req`, `mexp`, `jsdoc`, `rfc` |
| TypeScript only | `intf`, `type`, `union`, `enum`, `asconst`, `tfn`, `tafn`, `gfn`, `guard`, `sat`, `class`, `never`, and `rfc` with typed props in TSX |
| React, in JavaScript and TSX | `us`, `ue`, `uref`, `umemo`, `ucb` |

`desc`, `it` and `exp` use the `describe`, `it` and `expect` names that Vitest and Jest share.

## Language server and debugger

Language servers and debugging are off by default. When they are on, Winc uses this plugin for them
even while the plugin itself is off, and installs the plugin when it is needed.

**Language server.** Winc starts `typescript-language-server`, or `tsc --lsp` with TypeScript 7, for
JavaScript and TypeScript files, and `vue-language-server` for Vue files. Vue script features also
need `typescript-language-server`. Oxlint can be added as a second server.

**Debugger.** Winc starts js-debug and debugs the current JavaScript or TypeScript file or the
configurations of type `node` in `.winc/run.json`.

Winc shows the install command when a program is missing. A command of your own in the Winc settings
comes first.

## Known limits

- `node` must be on `PATH` to start the chosen version.
- The choice does not affect terminals, run configurations or other plugins.
- Names such as `lts/*` in `.nvmrc` are not resolved.
- The plugin does not download Node.js.
- Package scripts cannot be listed in a menu. Use Run Script for scripts other than test, start
  and build.
- Only the project folder is searched for a lockfile. If the open folder is one package of a
  workspace whose lockfile is in a parent folder, the package commands use npm.
- The `packageManager` field in `package.json` is not read. The lockfile decides.
- Yarn Plug'n'Play projects have no `node_modules`, so the commands that use npm packages do not
  find them there. Run those tools with `yarn` in the terminal.
- Problems are listed in the editor only for the background commands (Type Check and the ESLint
  commands). The terminal commands only turn locations into links.
- In a remote project the commands run on the remote host, which needs Node.js installed.
