# Task Manager

[English](README.md) · 简体中文

在侧栏集中展示并执行项目 `.winc/run.json` 中的任务，不必在终端面板的下拉列表里逐项翻找。

## 运行环境

- `PATH` 上有 Python 3（macOS/Linux 为 `python3`，Windows 为 `python`），无需第三方依赖。
- Winc 0.4.0 或更高版本（支持侧栏插件页面）。

## 功能

- **侧栏视图**：任务按「收藏夹」和「工作区」分组展示，组尾显示任务数量，支持筛选，并在
  `.winc/run.json` 变化时自动刷新。
- **运行**：双击任务行或点击运行按钮。遵循 `command`、`args`、`cwd`、`env` 与 `depends_on`
  （依赖按阶段先于目标任务执行），命令由 Winc 配置的默认 Shell 执行，输出显示在终端面板；
  「查看终端」可切回运行中任务的标签。
- **收藏**：收藏的任务仍保留在「工作区」中，同时出现在「收藏夹」；收藏与两个分组的展开/收起
  状态全局保存。
- **转到文件**：打开 `.winc/run.json` 并定位到该任务的定义行。
- **命令面板**：`Task Manager: Run Task...` 直接选择并运行任务；
  `Task Manager: Refresh Tasks` 重新读取配置文件。

## 许可证

[MIT](LICENSE)
