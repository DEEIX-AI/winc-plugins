# PHP

[English](README.md) · 简体中文

运行 PHP 文件，启动 PHP 内置 Web 服务器，运行 Composer 命令，并运行项目的 PHPUnit 测试。

## 所需程序

本插件会启动以下程序：

| 程序           | 系统            | 用途                             |
| -------------- | --------------- | -------------------------------- |
| `php`          | 全部            | 运行文件、内置服务器、运行测试   |
| `composer`     | macOS 与 Linux  | Composer 命令                    |
| `composer.bat` | Windows         | Composer 命令                    |

请安装 PHP，使用 Composer 命令时还须安装 Composer：

- **macOS：** 执行 `brew install php composer`。
- **Linux：** 使用发行版的软件包，例如在 Debian 与 Ubuntu 上执行 `sudo apt install php-cli composer`，在
  Fedora 上执行 `sudo dnf install php-cli composer`。Composer 也可以从 getcomposer.org 安装。
- **Windows：** 从 windows.php.net 获取 PHP（并将其所在目录加入 `PATH`），使用 getcomposer.org 提供的
  Composer-Setup 安装程序安装 Composer。该安装程序提供本插件启动的 `composer.bat`。

「运行测试」使用 Composer 安装到项目中的 PHPUnit，例如执行 `composer require --dev phpunit/phpunit` 之后。

## 命令

| 命令 | 作用 |
| ---- | ---- |
| PHP：运行文件 | 保存当前文件，在终端中从文件所在目录执行 `php <文件>`。 |
| PHP：启动内置服务器 | 询问文档根目录，在项目目录中执行 `php -S localhost:<端口> -t <目录>`。 |
| PHP：在文件所在目录启动内置服务器 | 在当前文件所在目录执行 `php -S localhost:<端口>`。 |
| Composer：安装依赖 | 执行 `composer install`。 |
| Composer：更新依赖 | 执行 `composer update`。 |
| Composer：重新生成自动加载文件 | 执行 `composer dump-autoload`。 |
| Composer：运行脚本 | 询问脚本名称，执行 `composer run-script <脚本>`。 |
| PHP：运行测试 | 在项目目录中执行 `php vendor/bin/phpunit`。 |

全部命令均在终端中运行。「运行文件」先保存当前文件，其他命令先保存全部文件。服务器持续运行，直到按 Ctrl+C
停止或关闭终端标签页。Composer 命令与「运行测试」从项目目录运行。

**可用范围。** 「运行文件」与「在文件所在目录启动内置服务器」适用于 `.php` 文件。「运行文件」提供插件栏
按钮、PHP 文档中的快捷键 `ctrl+alt+n`，以及文件、标签与编辑区右键菜单中的菜单项。「启动内置服务器」与
「运行测试」可用时，PHP 文档的插件栏上也显示这两个命令的按钮。「启动内置服务器」要求
项目顶层或 `public`、`web`、`htdocs` 目录中存在 `composer.json` 或 `.php` 文件。Composer 命令要求存在
`composer.json`。「运行测试」要求存在 `vendor/bin/phpunit`。这些项目命令位于文件树的目录右键菜单中。

**文档根目录。** 首次运行「启动内置服务器」时询问要提供的目录。默认值为 `public`、`web` 与 `htdocs` 中第一个
存在的目录。所选的值按项目记住。选择命令时按住 ⌥（Windows 与 Linux 上为 Alt）即可修改。「Composer：运行
脚本」以同样的方式记住脚本名称。

**问题位置。** 在终端输出中，形如
`PHP Parse error:  syntax error, unexpected token "}" in /app/index.php on line 7` 的 PHP 信息、未捕获的异常、
形如 `#0 /app/index.php(5): run()` 的调用栈帧，以及形如 `/app/tests/CalcTest.php:12` 的 PHPUnit 失败位置会
成为链接。内置服务器记录的错误同样适用。按住 ⌘（Windows 与 Linux 上为 Ctrl）点击即可打开文件并跳转到该行。

## 设置

| 设置 | 取值 | 默认值 |
| ---- | ---- | ------ |
| 服务器端口 | 1 至 65535 | 8000 |

两个服务器命令在 `localhost` 上监听的端口。

## 已知限制

- 「启动内置服务器」不使用路由脚本，因此需要路由脚本改写网址的框架可能只能正确提供 `index.php` 与已有的文件。
- 「运行测试」需要 Composer 2.2 及以上版本，这些版本将 `vendor/bin/phpunit` 生成为可由 `php` 运行的 PHP
  文件。命令未出现时，请先运行「Composer：安装依赖」。
- 「Composer：安装依赖」与「Composer：更新依赖」可能会下载软件包。「Composer：更新依赖」还会改写
  `composer.lock`。
- 在远程项目中，命令在远程主机上运行，远程主机须安装 PHP，服务器也在该主机上监听。
