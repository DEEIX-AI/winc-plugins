# Convert Tools for Winc

Small Winc plugin for selected-text conversions. Select text, open “Show All Commands”, search `convert:`, and run a command. The result replaces the selection and remains selected.

## Commands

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

## Shortcuts

- `ctrl+alt+u`: `convert: url encode`
- `ctrl+alt+shift+u`: `convert: url decode`
- `ctrl+alt+b`: `convert: base64 encode`
- `ctrl+alt+shift+b`: `convert: base64 decode`

The plugin does not use the network and does not read files. It runs with `python3` and only uses Python's standard library; there are no third-party package dependencies.
