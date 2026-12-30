# Winc Convert Tools

一个小型 Winc 文本转换插件。选中文本后，在「显示所有命令」里搜索 `convert:`，选择命令后会原地替换选区，并保持新文本被选中。

## 命令

- `convert: url encode`
- `convert: url decode`
- `convert: url encode url`
- `convert: form url encode`
- `convert: form url decode`
- `convert: base64 encode`
- `convert: base64 decode`
- `convert: md5`
- `convert: sha256`
- `convert: unix timestamp to datetime`
- `convert: datetime to unix timestamp`
- `convert: hex encode`
- `convert: hex decode`
- `convert: html escape`
- `convert: html unescape`
- `convert: unicode escape`
- `convert: unicode unescape`

## 快捷键

- `ctrl+alt+u`：`convert: url encode`
- `ctrl+alt+shift+u`：`convert: url decode`
- `ctrl+alt+b`：`convert: base64 encode`
- `ctrl+alt+shift+b`：`convert: base64 decode`

## 说明

- Unix 时间戳支持秒、毫秒、微秒、纳秒输入，会自动按数量级判断。
- 日期转 Unix 时间戳支持 `2026-12-30 20:00:00`、`2026-12-30`、ISO-8601 等常见格式；不带时区时按本机当前时区处理。
- Hex decode 会忽略空格、冒号、`0x`、`\\x` 等分隔写法。

插件不联网、不读取文件。它通过 `python3` 运行，并且只使用 Python 标准库；不需要安装任何第三方 Python 包。
