# Winc Official Plugins

Declarative plugins for [Winc](https://github.com/DEEIX-AI/Winc) that add run buttons, build and
test commands, problem matching and project tools for popular languages and toolchains.

The plugins call the tools you already have, such as compilers, package managers, `git` and
`curl`. They never download or install anything themselves. Each plugin folder has an
`OVERVIEW.md` that lists the programs it needs and how to install them on macOS, Linux and
Windows.

[中文说明](#中文说明)

## Install

1. In Winc, open **Settings > Plugins**.
2. Choose **Add plugin > Install from Git URL** and enter
   `https://github.com/DEEIX-AI/winc-plugins`.
3. Winc lists every plugin in this repository. Keep the ones you want selected and choose
   **Install**.
4. Turn on the installed plugins and approve the programs each one asks to start.

You can also find this repository under **Community plugins** on the same page, or download it
as a `.zip` and choose **Add plugin > Choose ZIP Archive**.

Requires Winc 0.2.713 or later (`0.2.720` or later for GitHub and GitLab).

## Plugins

### Languages

| Plugin                  | Id                 | What it adds                                                        |
| ----------------------- | ------------------ | ------------------------------------------------------------------- |
| C & C++                 | `winc.c-cpp`       | Compile, run and check files, sanitizers, compiler errors, snippets |
| Dart & Flutter          | `winc.dart`        | Run, test, analyze and format Dart, run, test and build Flutter     |
| Elixir                  | `winc.elixir`      | Run scripts, Mix compile, test and run, Phoenix server              |
| Erlang                  | `winc.erlang`      | Run escripts, rebar3 compile, tests and shell                       |
| Fortran                 | `winc.fortran`     | Compile and run with gfortran, fpm build, run and test              |
| Go                      | `winc.go`          | Run, test at cursor, build, vet, generate, snippets                 |
| Haskell                 | `winc.haskell`     | Run with runghc, Cabal and Stack build, run and test                |
| Java                    | `winc.java`        | Run source files, javac checks, JShell, snippets                    |
| JavaScript & TypeScript | `winc.javascript`  | Run JS and TS, scripts, tests, ESLint, Prettier, snippets           |
| Julia                   | `winc.julia`       | Run files and projects, instantiate, run tests                      |
| Kotlin                  | `winc.kotlin`      | Compile and run files, run Kotlin scripts                           |
| Lua                     | `winc.lua`         | Run with Lua or LuaJIT, LuaRocks make                               |
| Nim                     | `winc.nim`         | Compile and run, nimble build and test                              |
| OCaml                   | `winc.ocaml`       | Run with the toplevel, dune build, exec, test and format            |
| Perl                    | `winc.perl`        | Run scripts, syntax check, prove                                    |
| PHP                     | `winc.php`         | Run files, built-in server, Composer, PHPUnit                       |
| Python                  | `winc.python`      | Run, test at cursor, Ruff, mypy, venv, uv, Poetry, snippets         |
| R                       | `winc.r`           | Run scripts, R console, renv restore, R Markdown                    |
| Ruby                    | `winc.ruby`        | Run files, Bundler, Rake tasks and tests                            |
| Rust                    | `winc.rust`        | Cargo run, test at cursor, Clippy, check, doc, snippets             |
| Scala                   | `winc.scala`       | Run with Scala CLI, sbt compile, run and test                       |
| Shell Scripts           | `winc.shell`       | Run sh, bash, zsh and PowerShell scripts, ShellCheck                |
| Swift                   | `winc.swift`       | Run files, Swift package build, run and test                        |
| Zig                     | `winc.zig`         | Run files, zig build, run, test and format                          |
| .NET                    | `winc.dotnet`      | Run, build, test and watch C#, F# and VB projects, run C# files     |
| MPI                     | `winc.mpi`         | Compile with mpicc or mpicxx, run with mpirun or mpiexec            |

### Runtimes and build tools

| Plugin | Id            | What it adds                                         |
| ------ | ------------- | ---------------------------------------------------- |
| Bazel  | `winc.bazel`  | Build, test and run targets with bazelisk or bazel   |
| Bun    | `winc.bun`    | Run files, bun test, install and package scripts     |
| CMake  | `winc.cmake`  | Configure, presets, build, test, install and run     |
| Deno   | `winc.deno`   | Run files, test, tasks, check, lint and fmt          |
| Gradle | `winc.gradle` | Build, test and run with the Gradle Wrapper or gradle |
| Make   | `winc.make`   | Build, targets, clean and test                       |
| Maven  | `winc.maven`  | Build, test and package with the Maven Wrapper or mvn |
| Meson  | `winc.meson`  | Set up, compile, test and list targets               |

### Tools

| Plugin          | Id                     | What it adds                                                   |
| --------------- | ---------------------- | -------------------------------------------------------------- |
| Docker          | `winc.docker`          | Build, check and run images, Compose, containers, snippets     |
| GitHub          | `winc.github`          | Publish, open pages, permalinks, pull requests, gists          |
| GitLab          | `winc.gitlab`          | Publish, open pages, permalinks, merge requests, snippets      |
| Kubernetes      | `winc.kubernetes`      | Apply, diff and delete manifests, logs, contexts, snippets     |
| LaTeX           | `winc.latex`           | Build PDF with latexmk, rebuild on save, clean                 |
| Markdown Export | `winc.markdown-export` | Export Markdown to HTML, PDF and Word with pandoc              |
| Terraform       | `winc.terraform`       | Init, validate, plan, apply, format, workspaces, OpenTofu      |
| WebDAV          | `winc.webdav`          | Back up and sync Winc config to WebDAV (Nutstore, Nextcloud)   |

Every plugin puts its main actions, such as run, build, test and check, on the plugin toolbar
under the tabs. The bar only shows the buttons that apply to the current file and project. Every
command is also in the menus and the command palette, and language plugins keep `ctrl+alt+n` for
running the current file. Project commands appear only when the project has the matching files,
for example `Cargo.toml` or `pom.xml`.

## Repository layout

```text
winc-plugins/
├── python/
│   ├── plugin.json
│   ├── OVERVIEW.md
│   ├── CHANGELOG.md
│   ├── locales/
│   └── icons/
├── rust/
└── shared-icons/   source icons used by the plugins
```

Each plugin is an independent folder with its own id, version and changelog. `shared-icons/`
holds the source SVG icons in the Winc style. Plugins copy the icons they use into their own
`icons/` folder.

## License

[MIT](LICENSE)

## 中文说明

[Winc](https://github.com/DEEIX-AI/Winc) 的官方声明式插件，为常用语言和工具链提供运行按钮、
构建与测试命令、问题定位和项目工具。

插件只调用本机已有的程序，例如编译器、包管理器、`git` 和 `curl`，自身不会下载或安装任何内容。
每个插件目录中的 `OVERVIEW.md` 列出它需要的程序，以及在 macOS、Linux 和 Windows 上的安装方法。

### 安装

1. 在 Winc 中打开「设置 → 插件」。
2. 选择「添加插件 → 从 Git 地址安装」，输入 `https://github.com/DEEIX-AI/winc-plugins`。
3. Winc 列出本仓库中的全部插件，保留需要的插件并选择「安装」。
4. 开启已安装的插件，并批准它要启动的程序。

也可以在同一页的「社区插件」中找到本仓库，或者下载 `.zip` 压缩包后选择「添加插件 → 选择 ZIP 压缩包」。

需要 Winc 0.2.713 或更高版本（GitHub 和 GitLab 插件需要 `0.2.720` 或更高版本）。

### 插件

语言插件、运行时与构建工具、其他工具共 42 个，列表见上文英文部分的三张表。每个插件把运行、构建、
测试、检查等主要操作放在标签下方的插件栏中，插件栏只显示适用于当前文件和项目的按钮。全部命令也都在
菜单和命令面板中，语言插件仍保留运行当前文件的 `ctrl+alt+n` 快捷键。项目命令只在项目含有对应文件时
出现，例如 `Cargo.toml` 或 `pom.xml`。

### 许可证

[MIT](LICENSE)
