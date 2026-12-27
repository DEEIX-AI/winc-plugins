# Python

English · [简体中文](README.zh-CN.md)

Run Python files, modules, projects, tests and notebooks from Winc, lint and type check with Ruff
and mypy, manage the project's environment with venv, uv, Poetry or conda, and insert common Python
snippets. The plugin also provides the language servers and the debugger for Python.

## Requirements

The plugin starts these programs:

| Program      | Platform        | Used for                         |
| ------------ | --------------- | -------------------------------- |
| `sh`         | macOS and Linux | Most commands                    |
| `powershell` | Windows         | Most commands                    |
| `uv`         | All             | Sync Environment with uv         |
| `poetry`     | All             | Install with Poetry              |
| `jupyter`    | All             | Run Notebook                     |

The scripts started through `sh` and `powershell` run `python3`, `py`, `uv`, `poetry`, `conda`,
`ruff` or `mypy`, as described under "Interpreter" and "Lint and type check" below. Only the tools
a project uses need to be installed.

`sh` and Windows PowerShell come with the system. Install Python 3:

- **macOS:** `brew install python`, or the installer from python.org.
- **Linux:** the distribution package, for example `sudo apt install python3 python3-venv` on
  Debian and Ubuntu (Create Virtual Environment needs `python3-venv` there) or
  `sudo dnf install python3` on Fedora.
- **Windows:** the Python install manager or the installer from python.org. Both provide the `py`
  launcher, which the plugin uses.

pytest, Ruff and mypy are optional. Install them into the project's virtual environment, for
example by listing them in `requirements.txt` or with `uv add --dev pytest ruff mypy`. A Ruff or
mypy installed for the user (`uv tool install ruff`, `pipx install mypy`, `brew install ruff`) on
`PATH` works too.

uv, Poetry, conda and Jupyter are optional. Install them only if you use them:

- **uv:** `brew install uv` on macOS, or the standalone installer from docs.astral.sh/uv on every
  platform (`winget install astral-sh.uv` on Windows).
- **Poetry:** `pipx install poetry`, or the official installer from python-poetry.org.
- **conda:** Miniforge or Miniconda. Run `conda init` once so that `conda` is on `PATH`.
- **Jupyter:** `pipx install jupyter` or `uv tool install jupyterlab`, or `pip install jupyter` into
  an environment that is on `PATH`.

## Commands

| Command | What it does |
| ------- | ------------ |
| Python: Run File | Saves the current file and runs it in the terminal with the interpreter described below, from the file's folder. |
| Python: Run File with Arguments | Like Run File, and passes the program arguments you enter. |
| Python: Run Code Block | Runs the Python code block at the cursor of a Markdown file and shows its output in a notification. |
| Python: Run Project | Saves all files and runs the entry file from the project folder. |
| Python: Run Module | Asks for a module and its arguments and runs `python -m <module>` from the project folder. |
| Python: Run Tests | Saves all files and runs the project's tests with pytest or unittest. |
| Python: Run Current Test File | Saves all files and runs the tests in the current file. |
| Python: Run Test at Cursor | Saves all files and runs the test function, test method or test class at or above the cursor. |
| Python: Lint Project with Ruff | Saves all files and runs `ruff check` on the project folder in the background. |
| Python: Fix Project with Ruff | Saves all files and runs `ruff check --fix` on the project folder in the background. |
| Python: Format Project with Ruff | Saves all files and runs `ruff format` on the project folder in the background. |
| Python: Type Check Project with mypy | Saves all files and runs `mypy .` in the project folder in the background. |
| Python: Run Notebook | Saves the current notebook, asks for confirmation, then runs `jupyter nbconvert --to notebook --execute --inplace` on it. |
| Python: Create Virtual Environment | Runs `python3 -m venv .venv` (`py -m venv .venv` on Windows, or the chosen environment or the Python interpreter setting) in the project folder. |
| Python: Use Environment | Uses the chosen Python in this project. |
| Python: Install Requirements | Runs `pip install -r requirements.txt`. |
| Python: Install Project in Editable Mode | Runs `pip install -e .`. |
| Python: Sync Environment with uv | Saves all files and runs `uv sync` in the project folder. |
| Python: Add Packages with uv | Saves all files, asks for packages and runs `uv add <packages>` in the project folder. |
| Python: Install with Poetry | Saves all files and runs `poetry install` in the project folder. |

The Ruff and mypy commands run in the background. All other commands run in the terminal, so
scripts can read input.

**Where they appear.** Run File and Run File with Arguments are available for `.py` and `.pyw`
files. Run File has a toolbar button, the key binding `ctrl+alt+n` in Python documents, and an entry in
the file, tab and editor menus. The project commands are available when the project folder contains
`pyproject.toml`, `setup.py`, `setup.cfg`, `requirements.txt` or a `.py` file at the top level. Run
Current Test File has a toolbar button and entries in the file, tab and editor menus, and Run Test
at Cursor is in the editor menu. Install Requirements also needs
`requirements.txt`, and Install Project in Editable Mode needs `pyproject.toml`. The two uv commands
need `uv.lock` and Install with Poetry needs `poetry.lock` in the project folder. Run Notebook is
available for `.ipynb` files and has an entry in the file, tab and editor menus. Run Project, Run
Module, Run Tests, the Ruff and mypy commands and the environment commands are in the folder menu
of the file tree.

**Interpreter.** All commands that start Python choose how to start it, using the first rule that
applies. The commands look in the folder they run in (the project folder, or the file's folder for
Run File) and then in each folder above it, and use the nearest folder that contains `uv.lock`,
`poetry.lock` or `.venv`:

1. An environment is chosen for the project: its Python.
2. The Python interpreter setting is not empty: that program.
3. The nearest folder has `uv.lock`: `uv run python`.
4. The nearest folder has `poetry.lock`: `poetry run python`.
5. The nearest folder has `.venv/bin/python` (`.venv\Scripts\python.exe` on Windows): that interpreter.
6. The Conda environment setting is not empty: `conda run -n <environment> --no-capture-output python`.
7. Otherwise `python3` (`py` on Windows).

In a uv project the install commands run `uv pip install` instead, because environments created by
uv contain no pip. The install commands print which tool they use.

**Imports.** Run File and Run File with Arguments add the project root to `PYTHONPATH`, so a file in
a subfolder can import the project's other packages. The project root is the nearest folder, from the
file's folder upwards, that contains `pyproject.toml`, `setup.py`, `.venv` or `.git`. Without such a
folder `PYTHONPATH` stays unchanged.

**Python environment.** Open a Python file and click the Python icon in the status bar. The list
shows `.venv` and `venv` folders, conda, pyenv, uv and virtualenvwrapper environments, and Python on
`PATH`. Choose Automatic to remove the choice. It is stored in
`~/.local/state/winc-plugins/python-environments`
(`%LOCALAPPDATA%\winc-plugins\python-environments` on Windows), not in the project.

**uv and Poetry.** Sync Environment with uv creates or updates `.venv` from `uv.lock`. Add Packages
with uv asks for one or more requirements separated by spaces, for example
`requests httpx>=0.27`, and passes each one to `uv add` as a separate argument. Options such as
`--dev` can be included. The field is empty each time. Install with Poetry installs the dependencies
from `poetry.lock` and the project itself.

**Code blocks.** Run Code Block is in the context menu and the command palette of saved Markdown
files. It runs a fenced block marked `python` or `py` from the file's folder, with the text in the
editor. Each run starts fresh, so a block does not see the variables of another one, and `input()`
is not available. Error messages name the line in the Markdown file. Blocks never run on their own.

**Notebooks.** Run Notebook executes every cell with the kernel named in the notebook and writes
the outputs back into the same file, replacing the previous outputs. It asks for confirmation first.
The cells run with the notebook's folder as the working folder. When a cell fails, the error is
shown in the terminal and the file is left unchanged.

**Entry file.** Run Project asks for the entry file the first time. The default is the first of
`main.py`, `app.py`, `manage.py` and `src/*/__main__.py` that exists. The choice is remembered for
the project. Hold ⌥ (Alt on Windows and Linux) while choosing the command to change it. A
`__main__.py` inside a package (a folder with `__init__.py`) runs as `python -m <package>` with the
package's parent folder added to `PYTHONPATH`, so relative imports work.

**Tests.** Run Tests runs `python -m pytest` or `python -m unittest discover` in the project
folder. Run Current Test File passes the current file to the same runner. Run Test at Cursor finds
the nearest `test` function or method, and its class, at or above the cursor. With pytest it runs
the node such as `tests/test_app.py::TestLogin::test_password`. With unittest it runs the file with
`-k TestLogin.test_password`. On a class line it runs the whole class.

**Lint and type check.** The Ruff commands use the `ruff` next to the chosen Python when an
environment is chosen for the project and contains it. Otherwise they use `.venv/bin/ruff`
(`.venv\Scripts\ruff.exe` on Windows) of the nearest environment when it exists, and `ruff` on
`PATH` otherwise. The mypy command does the same with `mypy`. A `mypy` from `PATH` checks against
the packages of the chosen environment or the project's `.venv` through `--python-executable`. Both tools read their configuration from `pyproject.toml`,
`ruff.toml` or `mypy.ini`. Lint Project with Ruff and Type Check Project with mypy show the
problems in the editor, with the rule code such as `F401` or `arg-type`. A new run replaces the
previous results.

**Arguments.** Program and module arguments are split at spaces, and quotes are not interpreted.
They can be remembered per project: tick "Remember these values for this project", and hold ⌥ (Alt
on Windows and Linux) when choosing the command to change them.

## Settings

| Setting | Values | Default |
| ------- | ------ | ------- |
| Python interpreter | A program name or path, or empty for the automatic choice | Empty |
| Test runner | Automatic, pytest, unittest | Automatic |
| Conda environment | The name of a conda environment, or empty | Empty |

The Python interpreter setting takes a name on `PATH`, such as `python3.12`, or a path, such as
`~/envs/ml/bin/python`. It applies to every project.

Automatic uses pytest when the interpreter can import it, and unittest otherwise. pytest also runs
unittest style tests.

The Conda environment setting applies to every project, but only where no `uv.lock`, `poetry.lock`
or `.venv` decides the interpreter first. Leave it empty to use `python3` (`py` on Windows). It is
hidden while the Python interpreter setting is filled in, because it has no effect then.

## Snippets

38 snippets. Type the prefix and pick the snippet from the completion list, or use Insert Snippet
in the command palette. Snippets that use a module, such as `dataclass` or `Path`, do not add the
import.

| Group | Prefixes |
| ----- | -------- |
| Scripts | `main`, `amain`, `argparse`, `logging`, `logger` |
| Functions | `def`, `adef`, `defs`, `doc`, `cm`, `sm`, `prop`, `repr` |
| Types | `class`, `dc`, `enum`, `protocol`, `typeddict` |
| Context managers and files | `ctxm`, `ctxc`, `with`, `path`, `readtext` |
| Loops and comprehensions | `fore`, `fori`, `lc`, `dictc`, `setc` |
| Errors | `try`, `tryf` |
| Tools | `pd`, `timer`, `subprocess` |
| Tests | `test`, `fixture`, `param`, `raises`, `testcase` |

## Problem locations

In the terminal output, traceback lines such as `File "app.py", line 3` and pytest locations such as
`tests/test_app.py:7: AssertionError` become links. Hold ⌘ (Ctrl on Windows and Linux) and click
to open the file at that line. Ruff problems such as `app.py:1:8: F401 [*] ...` and mypy problems
such as `app.py:12:5: error: ...  [arg-type]` appear in the editor.

## Language server and debugger

Language servers and debugging are off by default. When they are on, Winc uses this plugin for them
even while the plugin itself is off, and installs the plugin when it is needed.

**Language server.** Winc starts the first installed of `basedpyright-langserver`,
`pyright-langserver`, `ty` and `pylsp` for Python files. Ruff can be added as a second server.

**Debugger.** Winc starts `debugpy` with the interpreter of the project and debugs the current
Python file or the configurations of type `python` in `.winc/run.json`. Install it with `python3 -m
pip install debugpy`.

Winc shows the install command when a program is missing. A command of your own in the Winc settings
comes first.

## Known limits

- The choice does not affect Run Notebook, the uv and Poetry commands, terminals or Winc's run button.
- Environments created by uv contain no pip, so the install commands fail when one is chosen.
- Only `uv.lock`, `poetry.lock` and a folder named `.venv` are detected. Environments with other
  names, and environments managed by other tools, are used only when you choose them. Poetry projects without `poetry.lock` are treated like plain projects until
  `poetry lock` has run.
- Because the commands look in the folders above the project, a `.venv`, `uv.lock` or
  `poetry.lock` in a parent folder is used when the project has none.
- conda environments cannot be activated. `conda run` starts Python inside the environment, which
  covers most uses.
- `uv run` and `poetry run` may create the environment or install missing packages before running.
- Run Notebook uses the `jupyter` found on `PATH`, not one installed in the project's environment.
  The kernel named in the notebook must be installed.
- `unittest discover` only finds `test*.py` files in the project folder and in packages below it.
- With unittest, Run Current Test File and Run Test at Cursor need the file to be inside the
  project folder.
- Run Test at Cursor recognizes functions whose names start with `test` and classes at the top
  level of the file. Nested functions and other test naming schemes are not recognized.
- Ruff and mypy problems in notebooks are not shown in the editor.
- The Ruff and mypy commands check the whole project folder. Exclusions come from the tools'
  configuration.
- Homebrew and several Linux distributions refuse `pip install` into the system Python. Create a
  virtual environment first.
- In a remote project the commands run on the remote host, which needs Python installed.
