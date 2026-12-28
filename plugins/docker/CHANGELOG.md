# Changelog

## 1.1.4

- List this plugin under `tools`, `snippets` in the Winc plugin catalog.

## 1.1.3

- The Compose service snippets offer a list for the restart policy.

## 1.1.2

- Adopt the versioned plugin manifest and repository layout.

## 1.1.1

- Commands that run in the terminal on Windows receive their file, setting and input values again.
  Their environment variables now start with `PLUGIN_`, because Winc removes `WINC_` variables
  before it starts the terminal.

## 1.1.0

- Build Current Dockerfile with a tag and a build context.
- Check Dockerfile runs `docker build --check` and shows build check warnings and syntax errors in
  the editor.
- Run Image asks for ports to publish. Its title no longer ends with an ellipsis.
- Compose Up (Attached), Compose Restart Service, List Containers, Open Shell in Container and
  Prune Unused Data, which asks for confirmation.
- Plugin toolbar buttons for Dockerfiles and Compose files, and Compose items in the file, tab and
  editor menus of Compose files.
- 20 Dockerfile snippets and 15 Compose snippets.

## 1.0.0

- First release.
- Build Image with a remembered tag, Run Image, and Build and Run Dockerfile.
- Compose Up, Compose Down, Compose Logs and Compose Status with `docker compose`.
- English and Simplified Chinese interface text.
