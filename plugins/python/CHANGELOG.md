# Changelog

## 1.5.1

- List this plugin under `languages`, `debuggers`, `snippets` in the Winc plugin catalog.

## 1.5.0

- Run Code Block runs the Python code block at the cursor of a Markdown file.
- The Conda environment setting is hidden while the Python interpreter setting is filled in, because
  it has no effect then.

## 1.4.0

- Provide the Python language servers.
- Provide the Python debugger.
- Requires Winc 0.4.0 or later.

## 1.3.0

- Run File and Run File with Arguments can import modules from the project root when the file is in a
  subfolder.

## 1.2.0

- Choose a Python environment per project from the status bar.
- Run File with Arguments requires arguments.
- Requires Winc 0.3.539 or later.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Run File now uses the project's environment. Every command looks for `uv.lock`, `poetry.lock` or
  `.venv` in its folder and the folders above it.
- Python interpreter setting to choose a specific interpreter for every command.
- Run File with Arguments, Run Module and Run Test at Cursor.
- Lint, Fix and Format Project with Ruff, and Type Check Project with mypy, with problems in the
  editor.
- Toolbar button for Run Current Test File, and Run Current Test File in the file, tab and editor
  menus.
- 35 new snippets, 38 in total.
- Removed the ellipsis from the Add Packages with uv title.

## 1.0.0

- First release.
- Run File, Run Project, Run Tests and Run Current Test File.
- Create Virtual Environment, Install Requirements and Install Project in Editable Mode.
- uv and Poetry projects: the commands pick `uv run` or `poetry run` from `uv.lock` or
  `poetry.lock`, plus Sync Environment with uv, Add Packages with uv and Install with Poetry.
- Conda environment setting, used through `conda run`.
- Run Notebook for `.ipynb` files.
- Test runner setting, traceback locations and snippets for a main guard, a dataclass and an
  argparse script.
