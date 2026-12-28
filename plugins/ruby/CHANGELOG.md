# Changelog

## 1.1.4

- List this plugin under `languages` in the Winc plugin catalog.

## 1.1.3

- Remove a wrong statement about language servers and formatters from the README.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Plugin toolbar button for Run Tests in Ruby files of projects with tests, next to Run File.
- Command and menu titles no longer end with an ellipsis.

## 1.0.0

- First release.
- Run File, with links for errors, backtraces and syntax errors in the terminal.
- Bundler: Install, Rake: Run Task… and Run Tests with RSpec or `rake test`, through `bundle exec`
  when the project has a `Gemfile`.
