# Changelog

## 1.3.1

- List this plugin under `languages`, `debuggers`, `snippets` in the Winc plugin catalog.

## 1.3.0

- Provide the JavaScript, TypeScript and Vue language servers.
- Provide the Node.js debugger.
- Requires Winc 0.4.0 or later.

## 1.2.0

- Choose a Node version per project from the status bar.
- Use the installed version named in `.nvmrc` or `.node-version`.
- Run File with Arguments requires arguments, and Run Script no longer defaults to `dev`.
- Requires Winc 0.3.539 or later.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- TypeScript runner setting: `node` (now with `--experimental-strip-types`, so Node.js 22.6 and
  later work), `tsx` or `ts-node`. tsx and ts-node also run `.tsx` files.
- Run File with Arguments.
- Test Current File and Run Test at Cursor with Vitest, Jest or `node --test`, chosen by the Test
  runner setting or automatically from the project's `node_modules`.
- Lint File, Lint Project and Fix Project with ESLint, with errors and warnings in the editor, and
  the Lint on save setting.
- Format File with Prettier replaces the document with Prettier's output.
- Type Check now runs the project's `tsc` with `node` on every platform and also finds a global
  TypeScript.
- Run Script asks for `dev` by default. Titles no longer end with an ellipsis.
- Toolbar buttons for Test Current File and Lint File with ESLint.
- 28 snippets shared by JavaScript and TypeScript, plus JavaScript, TypeScript and React snippets:
  38 in JavaScript and 40 in TypeScript.

## 1.0.0

- First release.
- Run File for JavaScript and TypeScript files with Node.js.
- Install Dependencies, Test, Start, Build and Run Script, run with npm, pnpm, Yarn or Bun chosen
  from the project's lockfile.
- TypeScript Type Check with diagnostics in the editor.
