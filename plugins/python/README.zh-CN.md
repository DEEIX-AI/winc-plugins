# Python

[English](README.md) · 简体中文

在 Winc 中运行 Python 文件、模块、项目、测试与笔记本，使用 Ruff 与 mypy 检查代码与类型，使用 venv、uv、
Poetry 或 conda 管理项目的环境，并提供常用的 Python 代码片段。本插件还提供 Python 的语言服务器
与调试器。

## 所需程序

本插件会启动以下程序：

| 程序         | 系统            | 用途                         |
| ------------ | --------------- | ---------------------------- |
| `sh`         | macOS 与 Linux  | 大多数命令                   |
| `powershell` | Windows         | 大多数命令                   |
| `uv`         | 全部            | 「使用 uv 同步环境」         |
| `poetry`     | 全部            | 「使用 Poetry 安装」         |
| `jupyter`    | 全部            | 运行笔记本                   |

经 `sh` 与 `powershell` 启动的脚本会运行 `python3`、`py`、`uv`、`poetry`、`conda`、`ruff` 或 `mypy`，详见下文
「解释器」与「代码与类型检查」。只需安装项目实际使用的工具。

`sh` 与 Windows PowerShell 随系统提供。Python 3 的安装方式如下：

- **macOS：** 执行 `brew install python`，或使用 python.org 提供的安装程序。
- **Linux：** 使用发行版的软件包，例如在 Debian 与 Ubuntu 上执行 `sudo apt install python3 python3-venv`
  （在这些发行版上，创建虚拟环境需要 `python3-venv`），在 Fedora 上执行 `sudo dnf install python3`。
- **Windows：** 使用 Python 安装管理器或 python.org 提供的安装程序。两者均提供本插件使用的 `py` 启动器。

pytest、Ruff 与 mypy 均为可选项。请将其安装到项目的虚拟环境中，例如在 `requirements.txt` 中列出，或运行
`uv add --dev pytest ruff mypy`。也可以使用为当前用户安装、位于 `PATH` 中的 Ruff 或 mypy（`uv tool install ruff`、
`pipx install mypy`、`brew install ruff`）。

uv、Poetry、conda 与 Jupyter 均为可选项，仅在使用时安装：

- **uv：** 在 macOS 上执行 `brew install uv`，或在任一系统上使用 docs.astral.sh/uv 提供的独立安装程序（Windows 上
  也可执行 `winget install astral-sh.uv`）。
- **Poetry：** 执行 `pipx install poetry`，或使用 python-poetry.org 提供的官方安装程序。
- **conda：** 安装 Miniforge 或 Miniconda，并执行一次 `conda init`，使 `conda` 位于 `PATH` 中。
- **Jupyter：** 执行 `pipx install jupyter` 或 `uv tool install jupyterlab`，或将 `jupyter` 用 `pip` 安装到位于
  `PATH` 中的环境。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| Python：运行文件 | 保存当前文件，在终端中以下文所述的解释器从文件所在目录运行该文件。 |
| Python：带参数运行文件 | 与「运行文件」相同，并把填写的参数传给程序。 |
| Python：运行代码块 | 运行 Markdown 文件中光标所在的 Python 代码块，并在通知中显示输出。 |
| Python：运行项目 | 保存全部文件，从项目目录运行入口文件。 |
| Python：运行模块 | 询问模块及其参数，从项目目录执行 `python -m <模块>`。 |
| Python：运行测试 | 保存全部文件，使用 pytest 或 unittest 运行项目的测试。 |
| Python：运行当前测试文件 | 保存全部文件，运行当前文件中的测试。 |
| Python：运行光标处的测试 | 保存全部文件，运行光标所在行及其上方的测试函数、测试方法或测试类。 |
| Python：使用 Ruff 检查项目 | 保存全部文件，在后台对项目目录执行 `ruff check`。 |
| Python：使用 Ruff 修复项目 | 保存全部文件，在后台对项目目录执行 `ruff check --fix`。 |
| Python：使用 Ruff 格式化项目 | 保存全部文件，在后台对项目目录执行 `ruff format`。 |
| Python：使用 mypy 检查项目类型 | 保存全部文件，在后台于项目目录执行 `mypy .`。 |
| Python：运行笔记本 | 保存当前笔记本，经确认后对其执行 `jupyter nbconvert --to notebook --execute --inplace`。 |
| Python：使用环境 | 在此项目中使用所选的 Python。 |
| Python：创建虚拟环境 | 在项目目录中执行 `python3 -m venv .venv`（Windows 上为 `py -m venv .venv`，或使用所选的环境或「Python 解释器」设置）。 |
| Python：安装依赖 | 执行 `pip install -r requirements.txt`。 |
| Python：以可编辑模式安装项目 | 执行 `pip install -e .`。 |
| Python：使用 uv 同步环境 | 保存全部文件，在项目目录中执行 `uv sync`。 |
| Python：使用 uv 添加软件包 | 保存全部文件，询问要添加的软件包，在项目目录中执行 `uv add <软件包>`。 |
| Python：使用 Poetry 安装 | 保存全部文件，在项目目录中执行 `poetry install`。 |

Ruff 与 mypy 命令在后台运行，其他命令均在终端中运行，脚本可以读取输入。

**可用范围。** 「运行文件」与「带参数运行文件」适用于 `.py` 与 `.pyw` 文件。「运行文件」提供插件栏按钮、Python
文档中的快捷键 `ctrl+alt+n`，以及文件、标签与编辑区右键菜单中的菜单项。项目目录中含有 `pyproject.toml`、
`setup.py`、`setup.cfg`、`requirements.txt` 或顶层的 `.py` 文件时，项目命令可用。「运行当前测试文件」提供插件栏
按钮以及文件、标签与编辑区菜单中的菜单项，「运行光标处的测试」位于编辑区菜单中。「安装依赖」还要求存在
`requirements.txt`，「以可编辑模式安装项目」还要求存在 `pyproject.toml`。两个 uv 命令要求项目目录中存在
`uv.lock`，「使用 Poetry 安装」要求存在 `poetry.lock`。「运行笔记本」适用于 `.ipynb` 文件，并提供文件、标签与
编辑区右键菜单中的菜单项。「运行项目」「运行模块」「运行测试」、Ruff 与 mypy 命令以及各个环境命令位于文件树的
目录右键菜单中。

**解释器。** 所有启动 Python 的命令按以下规则依次判断启动方式，采用第一条适用的规则。命令从其运行所在的目录
（项目目录，「运行文件」为文件所在目录）开始逐级向上查找，使用最近的含有 `uv.lock`、`poetry.lock` 或 `.venv`
的目录：

1. 已为该项目选择环境：使用其中的 Python。
2. 「Python 解释器」设置不为空：使用该程序。
3. 最近的目录含有 `uv.lock`：使用 `uv run python`。
4. 最近的目录含有 `poetry.lock`：使用 `poetry run python`。
5. 最近的目录含有 `.venv/bin/python`（Windows 上为 `.venv\Scripts\python.exe`）：使用该解释器。
6. 「Conda 环境」设置不为空：使用 `conda run -n <环境> --no-capture-output python`。
7. 其他情况：使用 `python3`（Windows 上为 `py`）。

在 uv 项目中，安装命令改为执行 `uv pip install`，因为 uv 创建的环境中不含 pip。安装命令会输出所用的工具。

**导入。** 「运行文件」与「带参数运行文件」将项目根目录加入 `PYTHONPATH`，因此子目录中的文件可以导入项目中的
其他包。项目根目录是从文件所在目录开始逐级向上查找时，最近的含有 `pyproject.toml`、`setup.py`、`.venv` 或
`.git` 的目录。没有这样的目录时，`PYTHONPATH` 保持不变。

**Python 环境。** 打开 Python 文件，点击状态栏的 Python 图标。列表包含 `.venv` 与 `venv` 目录，conda、pyenv、uv 与
virtualenvwrapper 的环境，以及 `PATH` 中的 Python。选择「自动」可取消选择。选择保存在
`~/.local/state/winc-plugins/python-environments`（Windows 上为
`%LOCALAPPDATA%\winc-plugins\python-environments`），不写入项目。

**uv 与 Poetry。** 「使用 uv 同步环境」依据 `uv.lock` 创建或更新 `.venv`。「使用 uv 添加软件包」询问一个或多个
以空格分隔的软件包要求，例如 `requests httpx>=0.27`，并将每一项作为单独的参数交给 `uv add`。可以包含
`--dev` 等选项。该字段每次均为空。「使用 Poetry 安装」安装 `poetry.lock` 中的依赖以及项目本身。

**代码块。** 「运行代码块」位于已保存的 Markdown 文件的右键菜单与命令面板中。它以文件所在目录为工作目录，运行标记为
`python` 或 `py` 的围栏代码块，使用编辑器中的当前内容。每次运行相互独立，看不到其他代码块的变量，也不能使用
`input()`。错误信息中的行号对应 Markdown 文件。代码块不会自动运行。

**笔记本。** 「运行笔记本」使用笔记本中指定的内核运行全部单元格，并将输出写回同一文件，替换原有的输出。
运行前会请用户确认。单元格以笔记本所在目录为工作目录运行。某个单元格出错时，错误显示在终端中，文件保持不变。

**入口文件。** 首次运行「运行项目」时询问入口文件。默认值为 `main.py`、`app.py`、`manage.py` 与
`src/*/__main__.py` 中第一个存在的文件。所选的值按项目记住。选择命令时按住 ⌥（Windows 与 Linux 上为 Alt）
即可修改。位于包（含有 `__init__.py` 的目录）中的 `__main__.py` 以 `python -m <包名>` 运行，并将包的上级目录
加入 `PYTHONPATH`，因此相对导入可以正常使用。

**测试。** 「运行测试」在项目目录中执行 `python -m pytest` 或 `python -m unittest discover`。「运行当前测试文件」
将当前文件交给同一测试框架。「运行光标处的测试」查找光标所在行及其上方最近的 `test` 函数或方法及其所属的类。使用
pytest 时运行形如 `tests/test_app.py::TestLogin::test_password` 的节点，使用 unittest 时以 `-k TestLogin.test_password`
运行该文件。光标位于类定义行时运行整个类。

**代码与类型检查。** 已为项目选择环境且其中含有 `ruff` 时，Ruff 命令使用它。否则在最近的环境中
存在 `.venv/bin/ruff`（Windows 上为 `.venv\Scripts\ruff.exe`）时使用它，其他情况使用 `PATH` 中的 `ruff`。mypy 命令对
`mypy` 采用相同的规则。使用 `PATH` 中的 `mypy` 时，通过 `--python-executable` 按所选环境或项目 `.venv` 中的软件包检查。两个工具都从 `pyproject.toml`、`ruff.toml` 或 `mypy.ini`
读取配置。「使用 Ruff 检查项目」与「使用 mypy 检查项目类型」把问题连同 `F401`、`arg-type` 等规则代码显示在编辑器
中，再次运行时替换上一次的结果。

**参数。** 程序参数与模块参数按空格拆分，不解析引号。这些值可以按项目记住：勾选「为此项目记住这些值」，之后按住
⌥（Windows 与 Linux 上为 Alt）选择命令即可修改。

## 设置

| 设置 | 取值 | 默认值 |
| ---- | ---- | ------ |
| Python 解释器 | 程序名称或路径，留空时自动选择 | 空 |
| 测试框架 | 自动、pytest、unittest | 自动 |
| Conda 环境 | conda 环境的名称，或留空 | 空 |

「Python 解释器」设置可以填写 `PATH` 中的程序名称，例如 `python3.12`，也可以填写路径，例如
`~/envs/ml/bin/python`。该设置对所有项目生效。

选择「自动」时，解释器能导入 pytest 则使用 pytest，否则使用 unittest。pytest 同样可以运行 unittest 风格的测试。

「Conda 环境」设置对所有项目生效，但只在 `uv.lock`、`poetry.lock` 与 `.venv` 均未决定解释器时使用。留空时使用
`python3`（Windows 上为 `py`）。填写了「Python 解释器」时它不起作用，因此会隐藏。

## 代码片段

提供 38 个代码片段。输入前缀后从补全列表中选择，或在命令面板中使用「插入代码片段」。使用某个模块的片段（例如
`dataclass` 或 `Path`）不会自动添加导入语句。前缀见上文英文部分的表格。

## 问题位置

在终端输出中，形如 `File "app.py", line 3` 的回溯行与形如 `tests/test_app.py:7: AssertionError` 的 pytest
位置会成为链接。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件并跳转到该行。形如 `app.py:1:8: F401 [*] ...` 的 Ruff 问题
与形如 `app.py:12:5: error: ...  [arg-type]` 的 mypy 问题显示在编辑器中。

## 语言服务器与调试器

语言服务器与调试默认关闭。开启后，即使本插件处于关闭状态，Winc 也会使用其中的声明，并在需要时自动安装本插件。

**语言服务器。** 依次选用已安装的 `basedpyright-langserver`、`pyright-langserver`、`ty` 与 `pylsp` 中的第一个，用于 Python
文件。可另外添加 Ruff 作为第二个服务器。

**调试器。** 以项目的解释器启动 `debugpy`，调试当前 Python 文件，或 `.winc/run.json` 中类型为 `python` 的配置。
安装命令为 `python3 -m pip install debugpy`。

缺少程序时，Winc 会显示安装命令。Winc 设置中自行填写的命令优先。

## 已知限制

- 选择不影响「运行笔记本」、uv 与 Poetry 命令、终端以及 Winc 的运行按钮。
- uv 创建的环境不含 pip，选择这类环境时安装命令会失败。
- 只识别 `uv.lock`、`poetry.lock` 与名为 `.venv` 的目录。其他名称的环境以及由其他工具管理的环境须自行选择
  后使用。没有 `poetry.lock` 的 Poetry 项目在执行 `poetry lock` 之前按普通项目处理。
- 命令会查找项目上方的目录，因此项目本身没有 `.venv`、`uv.lock` 或 `poetry.lock` 时，会使用上级目录中的这些文件。
- 无法激活 conda 环境。`conda run` 在环境中启动 Python，可以满足大多数用途。
- `uv run` 与 `poetry run` 可能在运行前创建环境或安装缺少的软件包。
- 「运行笔记本」使用 `PATH` 中的 `jupyter`，不使用安装在项目环境中的 Jupyter。笔记本中指定的内核须已安装。
- `unittest discover` 只查找项目目录及其下各个包中的 `test*.py` 文件。
- 使用 unittest 时，「运行当前测试文件」与「运行光标处的测试」要求该文件位于项目目录之内。
- 「运行光标处的测试」识别名称以 `test` 开头的函数以及文件顶层的类，不识别嵌套函数与其他测试命名方式。
- 笔记本中的 Ruff 与 mypy 问题不会显示在编辑器中。
- Ruff 与 mypy 命令检查整个项目目录，排除的文件由工具的配置决定。
- Homebrew 与部分 Linux 发行版不允许使用 `pip install` 向系统 Python 安装软件包，请先创建虚拟环境。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 Python。
