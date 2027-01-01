# Rust

[English](README.md) · 简体中文

运行、构建、测试、检查与格式化 Cargo 项目，以 `rustc` 运行单个 Rust 文件，在编辑器中显示编译错误与警告，并提供常用的 Rust 代码片段。

## 所需软件

插件启动 `cargo`，需要多个步骤的命令在 macOS 与 Linux 上启动 `sh`，在 Windows 上启动 `powershell`，并由它们启动 `rustc`。请使用 [rustup](https://rustup.rs) 安装 Rust：

| 系统          | 安装 Rust |
| ------------- | --------- |
| macOS、Linux  | 运行 `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \| sh`。macOS 上也可以运行 `brew install rustup`，再运行 `rustup-init` |
| Windows       | 运行 `winget install Rustlang.Rustup`。MSVC 工具链还需要 Visual Studio 生成工具，rustup 会提示安装 |

「Cargo Clippy 检查」需要 Clippy 组件，「Cargo 格式化」需要 rustfmt，可运行 `rustup component add clippy rustfmt` 安装。rustup 的默认配置已包含这两个组件。「Cargo 添加依赖」需要 Cargo 1.62 及以上版本。

`cargo` 与 `rustc` 须位于 Winc 所见的 `PATH` 中，通常为 `~/.cargo/bin`。在 macOS 上，Winc 启动之后安装的程序须重新启动 Winc 才能找到。

## 命令

| 命令                     | 位置                     | 显示条件                          | 作用 |
| ------------------------ | ------------------------ | --------------------------------- | ---- |
| 运行                     | 插件栏按钮、`ctrl+alt+n`、文件、标签与编辑区菜单 | `.rs` 文件 | 保存全部文件，在终端中运行当前文件。不属于 Cargo 包的文件以 `rustc` 编译，与「以 rustc 运行文件」相同。在包中，`examples/<名称>.rs` 以 `cargo run --example <名称>` 运行，`src/bin/<名称>.rs` 以 `cargo run --bin <名称>` 运行，其他文件运行包的主二进制目标 |
| 以 rustc 运行文件        | 文件、标签与编辑区菜单   | `.rs` 文件                        | 保存文件，以 `rustc --edition <版次>` 编译到系统临时目录（`$TMPDIR/winc-rust/<名称>` 或 `%TEMP%\winc-rust\<名称>.exe`），然后在终端中运行。程序的工作目录为文件所在目录 |
| 运行当前示例或二进制目标 | 文件、标签与编辑区菜单   | 含有 `Cargo.toml` 的项目中的 `.rs` 文件 | 运行当前文件对应的示例或二进制目标，其他文件提示不是示例或二进制目标 |
| 测试当前文件             | 插件栏按钮、文件、标签与编辑区菜单 | 含有 `Cargo.toml` 的项目中的 `.rs` 文件 | 在终端中运行当前文件的测试：`tests/<名称>.rs` 运行 `cargo test --test <名称>`，`src/lib.rs` 使用 `--lib`，`src/main.rs` 使用 `--bins`，`src/net/http.rs` 等模块运行 `cargo test <模块>::` |
| 测试光标处的函数         | 编辑区菜单               | 含有 `Cargo.toml` 的项目中的 `.rs` 文件 | 查找光标所在行及其上方最近的 `fn`，运行 `cargo test <名称>`，集成测试另加 `--test <文件>` |
| Cargo 运行               | 目录菜单                 | 项目含有 `Cargo.toml`             | 在终端中运行 `cargo run` |
| Cargo 带参数运行         | 目录菜单                 | 项目含有 `Cargo.toml`             | 在终端中以填写的参数运行 `cargo run -- <参数>` |
| Cargo 构建               | 目录菜单                 | 项目含有 `Cargo.toml`             | 在后台运行 `cargo build`，错误与警告显示在编辑器中 |
| Cargo 发布构建           | 目录菜单                 | 项目含有 `Cargo.toml`             | 在后台运行 `cargo build --release`，错误与警告显示在编辑器中 |
| Cargo 测试               | 目录菜单                 | 项目含有 `Cargo.toml`             | 在终端中运行 `cargo test` |
| Cargo 检查               | 目录菜单                 | 项目含有 `Cargo.toml`             | 在后台运行 `cargo check --all-targets`，错误与警告显示在编辑器中 |
| Cargo Clippy 检查        | 插件栏按钮、目录菜单     | 项目含有 `Cargo.toml`             | 在后台运行 `cargo clippy --all-targets`，检查结果显示在编辑器中 |
| Cargo 格式化             | 目录菜单                 | 项目含有 `Cargo.toml`             | 在后台运行 `cargo fmt`，格式化包或工作区中的全部文件 |
| Cargo 生成文档           | 目录菜单                 | 项目含有 `Cargo.toml`             | 在后台运行 `cargo doc --open`，完成后在浏览器中打开文档 |
| Cargo 添加依赖           | 目录菜单                 | 项目含有 `Cargo.toml`             | 询问要添加的 crate，在终端中运行 `cargo add`，例如 `serde --features derive` 或 `tokio@1 --features full` |

所有 Cargo 命令运行前保存全部文件。构建、发布构建、检查与 Clippy 检查传入 `--message-format=short`，使每个问题占一行 `文件:行:列`。

**问题。** 后台命令把错误与警告连同 `E0308` 等代码显示在编辑器中。在终端中，编译信息中的 `--> src/main.rs:5:38` 行以及 panic 的位置（例如 `thread 'tests::adds' panicked at src/lib.rs:10:9`）成为链接，按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件的对应行。

**参数。** 程序参数与 crate 按空格拆分，不解析引号。程序参数可以按项目记住：勾选「为此项目记住这些值」，之后按住 ⌥（Windows 与 Linux 上为 Alt）选择命令即可修改。

## 设置

| 设置             | 可选值                       | 默认值    |
| ---------------- | ---------------------------- | --------- |
| 单个文件的版次   | Rust 2015、2018、2021、2024  | Rust 2024 |
| Clippy 严格检查  | 开或关。为「Cargo Clippy 检查」加入 `-W clippy::pedantic` | 关 |

版次只用于以 `rustc` 编译的文件。Cargo 项目使用 `Cargo.toml` 中的版次。Rust 2024 需要 Rust 1.85 及以上版本。

## 代码片段

提供 40 个代码片段。输入前缀后从补全列表中选择，或在命令面板中使用「插入代码片段」。前缀见上文英文部分的表格。

## 语言服务器与调试器

语言服务器与调试默认关闭。开启后，即使本插件处于关闭状态，Winc 也会使用其中的声明，并在需要时自动安装本插件。

**语言服务器。** 为 Rust 文件启动 `rust-analyzer`，也可改用 `rust-glancer`。

**调试器。** 启动 `lldb-dap`，按 `.winc/run.json` 中类型为 `lldb` 的配置调试编译好的程序。Winc 可按当前文件生成
一个配置。Winc 0.4.408 或更高版本会打开一个终端标签页，
显示程序的输出并接收输入，Windows 上还需要 LLDB 23 或更新版本。

缺少程序时，Winc 会显示安装命令。Winc 设置中自行填写的命令优先。

## 已知限制

- 「以 rustc 运行文件」只编译一个文件，不链接任何 crate。使用 `Cargo.toml` 中依赖的代码须使用「运行」或「Cargo 运行」。
- 对于既非示例也非二进制目标的文件，「运行」使用包的主二进制目标，除非 `Cargo.toml` 设置了 `default-run`。包中有多个二进制目标且没有 `default-run` 时，「Cargo 运行」与「Cargo 带参数运行」会失败。
- 目标名称按文件路径得出。在 `Cargo.toml` 中以 `[[example]]`、`[[bin]]` 或 `[[test]]` 改名或移动的目标无法识别。
- 「测试光标处的函数」只按函数名称筛选，其他模块中的同名测试也会运行。光标处最近的函数不是测试时，筛选通常匹配不到任何测试。
- 「测试当前文件」按模块路径筛选，例如 `net::http::`，因此包中其他 crate 里路径后缀相同的模块也会运行。
- 菜单条件无法判断文件所在的目录，因此针对当前文件的命令对 Cargo 项目中的每个 `.rs` 文件都会显示。
- 「Cargo 运行」「Cargo 测试」等目录命令在项目目录中运行。项目目录不是工作区根目录时，Cargo 使用从该目录找到的包或工作区。
- 后台命令报告的路径相对于工作区根目录。Winc 项目为工作区根目录，或不属于更大工作区的单个包时，问题显示在正确的文件中。
