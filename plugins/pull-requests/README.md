# Pull Requests & Issues

English · [简体中文](README.zh-CN.md)

Review GitHub pull requests and GitLab merge requests in Winc, follow their CI, merge them and
answer issues.

The manifest requires Winc `>=0.4.0`.

## Requirements

The plugin runs the native program `.winc-bin/winc-pull-requests` (`winc-pull-requests.exe` on
Windows) and these programs:

| Program | Used for                                                |
| ------- | ------------------------------------------------------- |
| `git`   | Reading the remote repositories of the project          |
| `gh`    | GitHub and GitHub Enterprise, after `gh auth login`     |
| `glab`  | GitLab, after `glab auth login`                         |

Only the one for your server is needed.

| System  | GitHub CLI                     | GitLab CLI                 |
| ------- | ------------------------------ | -------------------------- |
| macOS   | `brew install gh`              | `brew install glab`        |
| Linux   | See <https://cli.github.com>   | See <https://gitlab.com/gitlab-org/cli> |
| Windows | `winget install GitHub.cli`    | `winget install GLab.GLab` |

For an SSH project, `git`, `gh` and `glab` run on the remote host. The plugin uses the account of
these programs and never sees a password or a token.

It asks for access to all files because Winc opens a new tab of a plugin only for a file. For each
page opened in a new tab, the plugin writes a small `.winc-github` or `.winc-gitlab` file with the
address and the number to the folder `winc-pull-requests` in the cache folder of your account. It
uses no other files.

## Opening the page

Choose **Pull Requests & Issues** in the menu of a repository in the Git panel, or in the command palette.
The page shows the repository of the remote `upstream`, otherwise `origin`. A selector appears when
there are more remotes. Without a remote, enter the address of a repository.

The tabs **Pull Requests** and **Issues** switch the list. The filters show open, merged and closed
entries, those waiting for your review or assigned to you, and your own. The search on GitHub also
takes filters such as `author:name` or `label:bug`. Enter `#12` there to open that number.

The button with the GitHub or GitLab icon opens the web page of what is shown. The controls and the
comment field stay in place while the content between them scrolls. The lower edge of the page says
that it is loading and what became of the last action.

## References

A reference such as `#12` in a description or a comment is a link, and so is `!12` on GitLab. The
setting **Open references such as #12** decides where it leads:

- **In the same tab** replaces the page. The button with the arrow goes back.
- **In a new tab** keeps the page and opens another tab.

The button with the arrow out of a frame opens a pull request or an issue in a new tab at any time.

## Reviewing

- **Conversation** shows the description, the comments and the unresolved threads. Click a thread
  to go to its place in the code. Threads without a place in the changed files are shown in full.
- **Files** lists the changed files. Click one to see its diff with the threads between the lines.
  Click a line number to comment on that line. **Open Diff** shows the whole file on both sides.
- Tick a file once you have viewed it. **Viewed, Next File** does that and opens the next one.
- **Approve** and **Request Changes** send the text in the field below as a review.

Comments and reviews are sent as soon as you press the button or Cmd+Enter (Ctrl+Enter on Windows
and Linux) in the field. They are not collected as drafts. A comment that you have not sent is still
there when you come back to its page, until the tab is closed.

## Issues

An issue shows its labels, assignees, milestone, description and comments. You can comment, close
and reopen it. On GitHub you choose between closing it as completed and as not planned. **New
Issue** opens the web page, where the templates of the repository are.

## CI and merging

**Checks** lists the checks of the latest commit, the failed ones first, with links to their logs.

- **Approve CI** starts the workflows of a fork that wait for a maintainer. Read the changes
  first, because the workflows run code of the fork. On GitLab, **Run Pipeline** starts a missing
  pipeline and **Run** starts a manual job.
- **Re-run Failed** repeats the failed jobs.
- **Merge** asks for the method and merges the commit that the page shows. If the branch has new
  commits, the server refuses. **Merge When Ready** merges once everything required has passed, or
  adds the pull request to the merge queue of the branch.
- **Update Branch**, **Convert to Draft**, **Ready for Review**, **Close** and **Reopen** do what
  they do on the web page.

The page shows only what your account may do. It does not refresh on its own, so press the refresh
button to see new results.

## Limits

- The viewed marks are stored on GitHub. GitLab has no interface for them, so there they last until
  the page is closed.
- The page reads up to 1,000 files, 1,000 checks and the last 100 comments, reviews and threads of
  a pull request, and says so when there are more. For GitLab it reads up to 1,000 discussions. Of
  an issue it reads the last 100 comments. Comments that are hidden on GitHub are left out.
- A diff shows up to 3,000 lines and 60,000 characters. **Open Diff** works for files whose two
  sides are up to about 1 MB together.
- Images in comments are not loaded. The page shows links to them.
