# Task Manager

English · [简体中文](README.zh-CN.md)

List and run the tasks declared in your project's `.winc/run.json` from a dedicated sidebar view,
instead of digging through the drop-down on the terminal panel.

## Requirements

- Python 3 on the `PATH` (`python3` on macOS/Linux, `python` on Windows). No third-party packages.
- Winc 0.4.0 or later (sidebar plugin pages).

## Features

- **Sidebar view**: tasks are grouped under **Favorites** and **Workspace**, each showing its task
  count, with a filter box and automatic reload when `.winc/run.json` changes.
- **Run**: double-click a task or use the Run button. `command`, `args`, `cwd`, `env` and
  `depends_on` are honoured; the command runs in the configured terminal Shell and its output
  appears in the terminal panel. Use **Show Terminal** to return to a running task's tab.
- **Favorites**: a favorite task stays in **Workspace** and is additionally listed under
  **Favorites**. Favorites and the expanded/collapsed state of both groups are saved globally.
- **Go to File**: opens `.winc/run.json` at the task's definition line.
- **Command palette**: `Task Manager: Run Task...` picks a task to run;
  `Task Manager: Refresh Tasks` reloads the configuration.

## License

[MIT](LICENSE)
