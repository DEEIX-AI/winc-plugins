# Ruby

English · [简体中文](README.zh-CN.md)

Run Ruby files, install gems with Bundler, and run Rake tasks and tests from Winc.

## Requirements

The plugin starts these programs:

| Program      | Platform        | Used for                                       |
| ------------ | --------------- | ---------------------------------------------- |
| `ruby`       | All             | Run File                                       |
| `bundle`     | macOS and Linux | Bundler: Install, and through `sh` with a `Gemfile` |
| `bundle.bat` | Windows         | Bundler: Install, and through `powershell` with a `Gemfile` |
| `rake`       | macOS and Linux | Rake: Run Task and Run Tests, through `sh`    |
| `rake.bat`   | Windows         | Rake: Run Task and Run Tests, through `powershell` |
| `rspec`      | macOS and Linux | Run Tests, through `sh`                        |
| `rspec.bat`  | Windows         | Run Tests, through `powershell`                |
| `sh`         | macOS and Linux | Rake: Run Task, Run Tests                     |
| `powershell` | Windows         | Rake: Run Task, Run Tests                     |

`sh` and Windows PowerShell come with the system. They run the scripts of Rake: Run Task and Run
Tests, which choose between `bundle exec`, `rake` and `rspec`. Install Ruby:

- **macOS:** `brew install ruby`, or a version manager such as rbenv or chruby. macOS includes an
  old system Ruby that works for simple scripts, but installing gems into it needs `sudo`.
- **Linux:** the distribution package, for example `sudo apt install ruby-full` on Debian and
  Ubuntu or `sudo dnf install ruby` on Fedora, or a version manager.
- **Windows:** the Ruby+Devkit build of RubyInstaller from rubyinstaller.org. RubyInstaller
  installs gem commands as `.bat` files, which is why the plugin starts `bundle.bat`, `rake.bat`
  and `rspec.bat`.

Ruby includes Bundler and Rake. RSpec is a gem: add `gem "rspec"` to the project's `Gemfile` and run
Bundler: Install.

## Commands

| Command | What it does |
| ------- | ------------ |
| Ruby: Run File | Saves the current file and runs `ruby <file>` in the terminal, from the file's folder. |
| Bundler: Install | Saves all files and runs `bundle install` in the project folder. |
| Rake: Run Task | Asks for a task and runs `bundle exec rake <task>` when the project has a `Gemfile`, else `rake <task>`. |
| Ruby: Run Tests | Runs RSpec when the project has `.rspec` or a `spec` folder, else `rake test`. With a `Gemfile`, both run through `bundle exec`. |

All commands run in the terminal, so scripts can read input. The project commands save all files
first and run from the project folder.

**Where they appear.** Run File is available for `.rb` files. It has a plugin toolbar button, the
key binding `ctrl+alt+n` in Ruby documents, and an entry in the file, tab and editor menus. Run
Tests also has a plugin toolbar button in Ruby documents when it is available. Bundler:
Install needs a `Gemfile` in the project folder. Rake: Run Task needs a `Rakefile`. Run Tests needs
a `Gemfile`, a `Rakefile`, `.rspec` or a `spec` folder. The three project commands are in the folder
menu of the file tree.

**Rake tasks.** Rake: Run Task asks for the task the first time and remembers it for the project.
Hold ⌥ (Alt on Windows and Linux) while choosing the command to change it. Enter one task, with
arguments in brackets if it takes any, for example `release[1.2.0]`.

**Problem locations.** In the terminal output, Ruby error and backtrace lines such as
`app.rb:3:in 'run': boom (RuntimeError)`, syntax errors such as `app.rb:5: syntax error`, RSpec
lines such as `rspec ./spec/calc_spec.rb:4 # Calc adds` and Minitest failures such as
`CalcTest#test_add [test/calc_test.rb:5]:` become links. Hold ⌘ (Ctrl on Windows and Linux) and
click to open the file at that line.

## Known limits

- Run File always uses `ruby` from `PATH`. With a version manager, Winc must be started from an
  environment where the manager has set `PATH`, or the manager must set it in the shell profile.
- With a `Gemfile`, Rake: Run Task and Run Tests need `rake` and `rspec` listed in it, since
  `bundle exec` only runs gems of the bundle.
- Run Tests chooses RSpec or `rake test` only by the files at the top of the project folder. Other
  test setups, such as Minitest without a `test` task in the `Rakefile`, are not detected.
- Bundler: Install may download gems.
- Only `Gemfile` is detected, not `gems.rb`.
- In a remote project the commands run on the remote host, which needs Ruby installed.
