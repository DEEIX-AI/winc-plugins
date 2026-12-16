# WebDAV Config Sync

Back up and sync the Winc `config.json`, including custom keybindings and other settings, to a
WebDAV server. Check whether the local and remote copies match, upload the local config and
download the remote config. The default server is Nutstore (Jianguoyun); Nextcloud, Synology and
other standard WebDAV servers work too.

## Requirements

| Program    | Used for                        | macOS and Linux                                  | Windows                     |
| ---------- | ------------------------------- | ------------------------------------------------ | --------------------------- |
| sh         | runs the commands on macOS and Linux | included                                    | not needed (Git Bash optional) |
| curl       | network requests on macOS and Linux  | included in macOS, `sudo apt install curl` | not needed                  |
| PowerShell | runs the commands on Windows    | not needed                                       | included in Windows         |

Winc starts `sh` on macOS and Linux and `powershell` on Windows. The `sh` script uses `curl`
and checks HTTP status codes itself; the PowerShell script uses `System.Net.HttpWebRequest` and
needs Windows PowerShell 5.1 or later. Git Bash on Windows can also run the `sh` script when
`curl` is on its `PATH`.

The commands are available in every window and do not need an open project.

## Nutstore (Jianguoyun) setup

1. Sign in at <https://www.jianguoyun.com> and open **Account info → Security options →
   Third-party apps management** (账户信息 → 安全选项 → 第三方应用管理).
2. Add an application password and copy it.
3. In Winc, open **Settings → Plugins → WebDAV Config Sync** and fill in the settings:
   - **WebDAV URL:** `https://dav.jianguoyun.com/dav/` (the default).
   - **Account:** the email address of your Nutstore account.
   - **App password:** the application password from step 2, not your login password.
   - **Remote config path:** `winc/config.json` by default; change it for other servers or paths.

## Commands

| Command             | What it does |
| ------------------- | ------------ |
| Check Sync Status   | Downloads the remote file to a temporary folder and compares sizes and SHA-256 hashes. Reports whether the local and remote copies are in sync, and reports when the remote file has not been uploaded yet |
| Upload Config       | Uploads `config.json` to the remote path. Skips the upload when the hashes already match. Otherwise creates missing parent folders, backs up an existing different remote file to `.bak`, uploads and reads it back to verify the hash |
| Download Config     | Downloads the remote file, verifies that it looks like a Winc config, backs up the existing local file to `.bak` and replaces the local file |

## Settings

| Setting           | Default                          | Description |
| ----------------- | -------------------------------- | ----------- |
| WebDAV URL        | `https://dav.jianguoyun.com/dav/` | Server base URL. HTTPS only, except `http://127.0.0.1` and `http://localhost` for local testing |
| Account           | empty                            | WebDAV account name; for Nutstore the account email |
| App password      | not set                          | WebDAV password; for Nutstore an application password. Stored in the system credential store |
| Remote config path | `winc/config.json`             | Path relative to the WebDAV root |
| Local config file | empty                            | Leave empty for the default location below; portable installs can use an absolute path or a path starting with `~/` |

The default local config file is:

- Windows: `%APPDATA%\winc\config.json`
- macOS: `~/Library/Application Support/winc/config.json`
- Linux: `$XDG_CONFIG_HOME/winc/config.json`, or `~/.config/winc/config.json` when
  `XDG_CONFIG_HOME` is not set

## Security

- `config.json` can contain API keys, tokens and other secrets, and it is uploaded as-is. Only
  use an HTTPS WebDAV URL; plain HTTP is accepted only for `127.0.0.1` and `localhost` testing.
- The password is a `secret` setting kept in the system credential store. Winc passes it to the
  script through an environment variable; the `sh` script writes it to `curl` through standard
  input, so it never appears on a command line or in the output.
- Upload backs up an existing different remote config to `<remotePath>.bak` before overwriting
  it. Download backs up the existing local config to `<localPath>.bak` before replacing it, the
  same naming Winc uses for its own config backups.
- Download rejects empty files, files over 8 MiB, non-UTF-8 content and HTML or other content
  that does not start like JSON or JSONC.
- After downloading, restart Winc or reload the window before editing settings so an old copy of
  the config is not written back over the downloaded one.

## Known limits

- Only one remote file is synced. There is no automatic background sync; run Upload Config or
  Download Config when needed.
- Config files are limited to 8 MiB and must look like JSON or JSONC (starting with `{` or `/`
  after an optional BOM and whitespace, and containing `}`).
- The remote backup uses the fixed name `<remotePath>.bak`, so each upload replaces the
  previous remote backup.
- Windows requires PowerShell 5.1 or later. The `sh` script needs `curl`,
  `sha256sum` or `shasum`.

---

# 中文

将 Winc 的 `config.json`（包含自定义快捷键和其他设置）备份并同步到 WebDAV 服务器。可以查看本地
与远端是否一致、上传本地配置以及下载远端配置。默认服务器为坚果云，也兼容 Nextcloud、群晖等标准
WebDAV 服务。

## 所需软件

| 程序       | 用途                               | macOS 与 Linux                                   | Windows                        |
| ---------- | ---------------------------------- | ------------------------------------------------ | ------------------------------ |
| sh         | 在 macOS 和 Linux 上运行命令       | 系统自带                                         | 不需要（可选 Git Bash）        |
| curl       | 在 macOS 和 Linux 上发起网络请求   | macOS 已自带，`sudo apt install curl`           | 不需要                         |
| PowerShell | 在 Windows 上运行命令              | 不需要                                           | Windows 自带                   |

Winc 在 macOS 和 Linux 上启动 `sh`，在 Windows 上启动 `powershell`。`sh` 脚本使用 `curl`
并自行检查 HTTP 状态码；PowerShell 脚本使用 `System.Net.HttpWebRequest`，需要 Windows
PowerShell 5.1 或更高版本。Windows 上的 Git Bash 在 `PATH` 中包含 `curl` 时也可以运行 `sh`
脚本。

所有命令在任何窗口中都可用，不需要打开项目。

## 坚果云设置步骤

1. 登录 <https://www.jianguoyun.com>，打开「账户信息 → 安全选项 → 第三方应用管理」。
2. 添加应用密码并复制。
3. 在 Winc 中打开「设置 → 插件 → WebDAV 配置同步」并填写设置：
   - **WebDAV 地址：** `https://dav.jianguoyun.com/dav/`（默认值）。
   - **账号：** 坚果云账号的邮箱地址。
   - **应用密码：** 第 2 步生成的应用密码，不是登录密码。
   - **远端配置路径：** 默认 `winc/config.json`，使用其他服务器或路径时可修改。

## 命令

| 命令         | 作用 |
| ------------ | ---- |
| 查看同步状态 | 将远端文件下载到临时目录，比较大小与 SHA-256 哈希，显示本地与远端是否同步，以及远端是否尚未上传 |
| 上传配置     | 将 `config.json` 上传到远端路径。哈希已相同时跳过上传；否则自动创建缺失的上级文件夹，把不同的旧远端文件备份为 `.bak`，上传后回读校验哈希 |
| 下载配置     | 下载远端文件并校验内容是否为 Winc 配置，把已有本地文件备份为 `.bak` 后替换本地文件 |

## 设置

| 设置           | 默认值                              | 说明 |
| -------------- | ----------------------------------- | ---- |
| WebDAV 地址    | `https://dav.jianguoyun.com/dav/`   | 服务器基础地址。仅允许 HTTPS，本地测试可使用 `http://127.0.0.1` 和 `http://localhost` |
| 账号           | 空                                  | WebDAV 账号名称；坚果云填写账号邮箱 |
| 应用密码       | 未设置                              | WebDAV 密码；坚果云填写应用密码。保存在系统凭据存储中 |
| 远端配置路径   | `winc/config.json`                 | 相对于 WebDAV 根目录的路径 |
| 本地配置文件   | 空                                  | 留空使用下方默认位置；便携版可填写绝对路径或以 `~/` 开头的路径 |

默认本地配置文件位置：

- Windows：`%APPDATA%\winc\config.json`
- macOS：`~/Library/Application Support/winc/config.json`
- Linux：`$XDG_CONFIG_HOME/winc/config.json`，未设置 `XDG_CONFIG_HOME` 时为
  `~/.config/winc/config.json`

## 安全说明

- `config.json` 可能包含 API key、令牌等敏感信息，上传时按原样发送。请只使用 HTTPS 的
  WebDAV 地址；仅 `127.0.0.1` 和 `localhost` 本地测试接受明文 HTTP。
- 密码是 `secret` 类型设置，保存在系统凭据存储中。Winc 通过环境变量把它传给脚本；`sh`
  脚本通过标准输入把凭据写入 `curl`，密码不会出现在命令行或输出中。
- 上传前会把不同的旧远端配置备份为 `<remotePath>.bak`；下载前会把已有本地配置备份为
  `<localPath>.bak`，与 Winc 自己的配置备份命名一致。
- 下载会拒绝空文件、超过 8 MiB 的文件、非 UTF-8 内容，以及以 HTML 等不是 JSON 或 JSONC
  开头的内容。
- 下载完成后请重启 Winc 或重新加载窗口，再编辑设置，避免旧配置被写回并覆盖下载的配置。

## 已知限制

- 仅同步一个远端文件，没有自动后台同步；需要时手动运行「上传配置」或「下载配置」。
- 配置文件上限为 8 MiB，且必须看起来像 JSON 或 JSONC（去除可选的 BOM 和空白后以 `{` 或
  `/` 开头，并包含 `}`）。
- 远端备份固定使用 `<remotePath>.bak`，每次上传会覆盖上一次的远端备份。
- Windows 需要 PowerShell 5.1 或更高版本；`sh` 脚本需要 `curl` 以及 `sha256sum` 或
  `shasum`。
