# Changelog

## 1.3.3

- List this plugin under `source-control` in the Winc plugin catalog.

## 1.3.2

- Adopt the versioned plugin manifest and repository layout.

## 1.3.1

- Publish to GitHub receives the token setting again, and on Windows also the repository name,
  visibility and description. Check Out Pull Request on Windows receives the pull request number
  again. Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_`
  variables before it starts the terminal.

## 1.3.0

- Clone Repository from GitHub: choose one of your repositories, listed by the GitHub CLI, and a
  parent folder. The clone opens in this window when no folder is open, otherwise in a new window.
  Needs Winc 0.2.720 or later and a signed in GitHub CLI.

## 1.2.0

- The repository commands and their menu items appear only when the `origin` remote, or any remote
  when there is no `origin`, is on github.com. Projects hosted elsewhere no longer show them.

## 1.1.0

- Copy GitHub Permalink, Open Blame on GitHub and Open Commit on GitHub.
- Open Pull Request for Current Branch, with the GitHub CLI when it is installed.
- Open Pull Requests, New Issue and Open Releases on GitHub.
- Check Out Pull Request by number, with `gh pr checkout` or `git fetch`.
- The project menu also lists Open Pull Request for Current Branch.

## 1.0.0

- Publish to GitHub: create a repository from the project and push it.
- Open Repository, Open File, Open Issues and Open Actions on GitHub.
- Create Pull Request: push the branch when needed and open the compare page.
- Create Gist from Selection and Create Gist from File.
- Settings for the access token, default visibility and remote protocol.
- English and Simplified Chinese interface text.
