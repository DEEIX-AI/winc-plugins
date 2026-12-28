# Changelog

## 1.2.3

- List this plugin under `source-control` in the Winc plugin catalog.

## 1.2.2

- Adopt the versioned plugin manifest and repository layout.

## 1.2.1

- Publish to GitLab receives the token and instance address settings again, and on Windows also
  the project details. Create Merge Request and Check Out Merge Request receive the instance
  address again, and on Windows Check Out Merge Request also receives the merge request number.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.2.0

- Clone Project from GitLab: choose one of your projects, listed by the GitLab CLI, and a parent
  folder. The clone opens in this window when no folder is open, otherwise in a new window. Needs
  Winc 0.2.720 or later and a GitLab CLI signed in to the instance URL.

## 1.1.0

- The project commands and their menu items appear only when the `origin` remote, or any remote
  when there is no `origin`, is on the host of the instance URL or on a host whose name contains
  `gitlab`. Projects hosted elsewhere, such as on github.com, no longer show them.

## 1.0.0

- First release.
- Publish to GitLab: create a project in your namespace or a group and push it.
- Open Project, Open File, Open Blame, Open Commit, Open Issues, New Issue, Open Merge Requests,
  Open Pipelines and Open Releases on GitLab.
- Copy GitLab Permalink to the cursor line at the current commit.
- Create Merge Request: push the branch when needed and open the new merge request page with the
  source branch filled in.
- Open Merge Request for Current Branch and Check Out Merge Request, with the GitLab CLI when it is
  installed.
- Create Snippet from Selection and Create Snippet from File.
- GitLab.com and self-managed instances, SSH and HTTPS remotes, nested groups.
- Settings for the access token, instance URL, default visibility and remote protocol.
- English and Simplified Chinese interface text.
