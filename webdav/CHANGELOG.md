# Changelog

## 1.0.0

- Check Sync Status, Upload Config and Download Config commands for the Winc config file.
- Settings for the WebDAV URL, account, app password, remote path and optional local config path.
- Defaults to Nutstore (Jianguoyun) WebDAV and works with other standard WebDAV servers.
- Upload creates missing parent folders, skips identical files, backs up a different remote copy to
  `.bak` and verifies the uploaded bytes by reading them back.
- Download checks that the remote content looks like a Winc config, backs up the local file to
  `.bak` and replaces it.
- Cross-platform scripts for macOS and Linux (`sh` with `curl`) and Windows (PowerShell 5.1) with
  matching behavior and output.
- English and Simplified Chinese interface text.
