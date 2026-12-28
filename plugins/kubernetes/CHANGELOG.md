# Changelog

## 1.2.4

- List this plugin under `tools`, `snippets` in the Winc plugin catalog.

## 1.2.3

- The Ingress, Job and CronJob snippets offer a list for the path type and the restart policy.

## 1.2.2

- Adopt the versioned plugin manifest and repository layout.

## 1.2.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.2.0

- Plugin toolbar buttons for Diff Current File and Apply Current File in YAML files. Apply still
  asks for confirmation.

## 1.1.0

- Delete Current File, with the context and a server-side dry run shown before deleting.
- Rollout Status, Port Forward, List Contexts, Switch Context and Set Namespace.
- YAML errors from Apply, Diff and Delete become links to the file and line in the terminal.
- 17 snippets for common manifests and container settings.
- Logs no longer ends with an ellipsis.

## 1.0.0

- First release.
- Apply Current File, with the context and a server-side dry run shown before applying.
- Diff Current File, Get Pods, Current Context and Logs.
- English and Simplified Chinese interface text.
