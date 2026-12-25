# PHP

English · [简体中文](README.zh-CN.md)

Run PHP files, start PHP's built-in web server, run Composer commands and run the project's PHPUnit
tests.

## Requirements

The plugin starts these programs:

| Program        | Platform        | Used for                                   |
| -------------- | --------------- | ------------------------------------------ |
| `php`          | All             | Run File, the built-in server, Run Tests   |
| `composer`     | macOS and Linux | Composer commands                          |
| `composer.bat` | Windows         | Composer commands                          |

Install PHP, and Composer for the Composer commands:

- **macOS:** `brew install php composer`.
- **Linux:** the distribution packages, for example `sudo apt install php-cli composer` on Debian
  and Ubuntu or `sudo dnf install php-cli composer` on Fedora. Composer can also be installed from
  getcomposer.org.
- **Windows:** PHP from windows.php.net (add its folder to `PATH`), and Composer with the
  Composer-Setup installer from getcomposer.org. The installer provides `composer.bat`, which the
  plugin starts.

Run Tests uses the PHPUnit that Composer installs into the project, for example after
`composer require --dev phpunit/phpunit`.

## Commands

| Command | What it does |
| ------- | ------------ |
| PHP: Run File | Saves the current file and runs `php <file>` in the terminal, from the file's folder. |
| PHP: Start Built-in Server | Asks for the document root and runs `php -S localhost:<port> -t <folder>` in the project folder. |
| PHP: Start Built-in Server in File Folder | Runs `php -S localhost:<port>` in the current file's folder. |
| Composer: Install | Runs `composer install`. |
| Composer: Update | Runs `composer update`. |
| Composer: Dump Autoload | Runs `composer dump-autoload`. |
| Composer: Run Script | Asks for a script name and runs `composer run-script <script>`. |
| PHP: Run Tests | Runs `php vendor/bin/phpunit` in the project folder. |

All commands run in the terminal and save all files first, except Run File, which saves the current
file. The servers run until you stop them with Ctrl+C or close the terminal tab. The Composer
commands and Run Tests run from the project folder.

**Where they appear.** Run File and Start Built-in Server in File Folder are available for `.php`
files. Run File has a plugin toolbar button, the key binding `ctrl+alt+n` in PHP documents, and an
entry in the file, tab and editor menus. PHP documents also show plugin toolbar buttons for Start
Built-in Server and Run Tests when these commands are available. Start Built-in Server needs `composer.json` or a `.php` file at the
top of the project or in `public`, `web` or `htdocs`. The Composer commands need `composer.json`.
Run Tests needs `vendor/bin/phpunit`. These project commands are in the folder menu of the file
tree.

**Document root.** Start Built-in Server asks for the folder to serve the first time. The default is
the first of `public`, `web` and `htdocs` that exists. The choice is remembered for the project.
Hold ⌥ (Alt on Windows and Linux) while choosing the command to change it. Composer: Run Script
remembers the script name the same way.

**Problem locations.** In the terminal output, PHP messages such as
`PHP Parse error:  syntax error, unexpected token "}" in /app/index.php on line 7`, uncaught
exceptions, stack trace frames such as `#0 /app/index.php(5): run()` and PHPUnit failure locations
such as `/app/tests/CalcTest.php:12` become links. The same applies to errors the built-in server
logs. Hold ⌘ (Ctrl on Windows and Linux) and click to open the file at that line.

## Settings

| Setting | Values | Default |
| ------- | ------ | ------- |
| Server port | 1 to 65535 | 8000 |

The port both server commands listen on, at `localhost`.

## Known limits

- Start Built-in Server uses no router script, so frameworks that need one for URL rewriting may
  serve only `index.php` and existing files correctly.
- Run Tests needs Composer 2.2 or later, which makes `vendor/bin/phpunit` a PHP file that `php`
  can run. Run Composer: Install first if the command is missing.
- Composer: Install and Composer: Update may download packages. Composer: Update also rewrites
  `composer.lock`.
- In a remote project the commands run on the remote host, which needs PHP installed, and the server
  listens on that host.
