# Agent

English · [简体中文](README.zh-CN.md)

A chat in a panel beside the editor for coding agents that speak the
[Agent Client Protocol](https://agentclientprotocol.com): Claude Code, Codex, Gemini CLI and the
other agents of the Agent Client Protocol registry, or a command of your own. The agent reads and searches your project, runs its tools and
commands, and changes files. Review the changes under the chat and choose which to keep or reject.

Hover over the status dot right of the agent button to check the connection or over the agent
button to see the chat title.
The agent button shows the icon and name of the agent with a down arrow. Choose it to open the
picker. It has a search box with a close button at the right end
and one row for each agent. The search box has the focus, so type a name to search. **Up** and
**Down** move the highlighted row and wrap around at the ends, **Enter** switches to the
highlighted agent and **Escape** returns to the chat. Choosing a row switches to that agent too.
Each row has the icon and the name of the agent, a muted remark behind the name when one applies
and a check at the right end for the current agent. The remark says **Needs Node.js**
when the agent is an npm package that is not installed and `npm` is not on the `PATH`. For a folder on an SSH host no remark shows, because
the agents are cached on the host.
The agents you have used come first, above a separator. **Add custom…** stays below the list. The search matches the
names, and **No matching agents** shows when none does. An empty chat switches to the
agent, and otherwise the agent opens in a new tab. The agent continues its last chat of the folder,
or shows the tab that has it. In a chat that you opened with **New chat** it starts a new one. Choose the close button, press **Escape** in the search box or choose the agent button
again to return to the chat without switching.

The close, **New chat** and **History** buttons stay in place in every state. They are dimmed while they
do not apply.

**New chat** opens another chat in a new tab, unless the chat is still empty. With two or more chats
their titles show as tabs below the top bar. Each chat has its own agent, session, draft and list of
changes, and keeps working while you look at another. A tab shows **○** while its chat works and
**●** when it waits for you, after a reply, a permission request or a failure. The close button at
the right end of the tabs closes the chat that is shown and ends its agent. When a reply or a
subagent is running or messages are queued it first asks in the chat, with what will be stopped or
dropped above the buttons **Close chat** and **Cancel**. A single chat has its close button left of
**New chat**. Closing it ends the agent and shows the picker, and the next agent you choose starts a
new chat. The tabs last until Winc closes or the folder changes, and
closed chats stay in the history.

The first time you open the panel it shows the picker, and nothing is downloaded or started until
you choose an agent. If you go back to the chat without choosing,
**Reconnect** starts the agent named in the top bar. Later the agent starts when the panel opens
and again when you pick another agent. While the chat is
empty, the panel shows the icon of the agent, large and faded, in the colour of its brand, and
no text. It also stands above the text while the agent starts, when it asks you to sign in and when it fails. Agents without a known brand colour
get a neutral grey. The icon makes room while something shows above the input, such as the list
of commands, a confirmation or the changed files. Type a message and press **Enter** or choose
**Send**. **Shift+Enter** starts a new line. **Stop** ends a reply. When the agent is still working 5 seconds after **Stop**, choose **Stop** again to start
the agent anew. Open or close the panel with the
button at the right end of the status bar. The panel sits on the right of the editor, and you can
drag its edge to resize it.

The button with the arrows at the right end of the top bar opens the chats in an editor tab. There it
moves them back to the panel, and so does closing the tab. The button needs Winc 0.4.408 or later and
is left out in a very narrow panel.

While the agent is not running, the chat shows a **Reconnect** button. If the agent program ends or cannot start, the chat says **Not connected
to** the agent with a short reason and a **Reconnect** button. A longer text is under **Details**, and the status dot tells the reason on hover. If the agent starts again while the chat shows an earlier conversation,
the chat adds a notice that the agent starts a new chat and cannot see the messages above.

## Messages and commands

While the agent works, the chat ends with a **Thinking** line. It stays while a reply arrives and
goes away during a tool call and at the end of the turn. Thoughts of the agent keep their own collapsible entry. While a thought is the
last entry and still streaming, its title is **Thinking** with moving dots in place of the line,
and afterwards it reads **Thought**. The working line sits above any queued messages, so the
queue stays last.

The input stays enabled while the agent works, and its placeholder reads **Queue a follow-up…**,
**Waiting for approval** while a permission request is open or **Waiting for your answer** while
a question is open. While the agent starts or asks you
to sign in, and after it failed, you can already write a message. It stays in the input, and
**Send** works once the agent is ready.
A message sent with **Enter** during a reply joins the queue and appears in the chat with the word
**Queued** and icon buttons at the right end. **Add to the current reply** gives the message to the
agent without stopping it, and the agent reads it after its current step. The button shows for agents
that support this, such as Claude, Codex and OpenCode, and not for commands. **Stop and send**
stops the current reply, waits for it to end and sends that message. When a reply ends normally,
the queued messages are sent one at a time in order. **Stop** ends the reply with the notice
**Stopped** and sends nothing, and the messages that are left say **Not sent**, each with a
**Send now** button. A reply that ends with an error pauses them too. They stay paused
when you send another message, until you choose **Send now**. Queued messages are dropped when you close the chat.

When the agent asks a question, a card at the end of the chat shows its choices. A click on a choice
answers. You can also type another answer and press **Enter**, or choose **Skip**. A card with several
questions, or one that allows several choices, is sent with **Send**.

After a reply, the empty input can show a message in gray that the agent suggests to send next.
**Tab** puts it into the input, where you can change and send it. Claude suggests messages from the
second reply on, which takes one more request per reply. The setting for prompt suggestions in Claude Code turns this off.

**Up** in the empty input brings back your last message, and again the ones before it. **Down** goes
to the newer ones and back to the empty input. Images and code of the message are not added again.

A link to a file of the folder in a message opens the file, at its line when the link names one.

**Alt+Cmd+I** on macOS and **Ctrl+Alt+I** on Linux and Windows add the text you selected in the editor to
the message. When nothing is selected, they put the file and the line of the caret into the input,
such as `src/main.rs:42`.

Added code gets a name at the caret of the input, such as `[main.rs:12-30]`, which you can move and
write about, and a button above the input whose tooltip shows its first lines. Code leaves the
message when you delete its name or choose the button, and comes back when you undo that or write
the name again. Before Winc 0.4.408 the name goes to the end of the text. The agent gets the code in
the order in which your text names it. A second file with the same name and lines is named by its
path.

With **Concise chat** in the settings, the chat leaves out thoughts and tool calls and ends with
the current tool call or **Thinking** while the agent works. Messages, subagents, permission requests and the changed files still show.

Each tool call is one row with its icon, title, line counts and status. A command is shown in
coloured monospaced text, and its output in muted monospaced text. Choose a row with an arrow to show or hide its details. The details show what the row
does not say: a title that was cut, the full command, the last 4 lines of the output, with **…** above them when
the output is longer, and a **Diff** button, with the path and the line counts of
each file when there are several. They say how many more diffs are not shown when there are more
than five.

Each subagent that the agent starts is one row as well, with its name and status. While it works, its
latest step is shown below in muted text. Choose the row to see what the subagent was asked, its tool
calls and its answer in place of the chat, and the arrow at the top to go back. **Stop** beside the
name ends the work of that subagent alone. Subagents that outlast the reply keep working, and the
status dot stays yellow until they are done. A permission request of a subagent names it and shows at
the end of the chat, so you can answer without opening its row. This works with agents that report
subagents as sessions of their own, such as Claude Code and Codex.

Some agents, such as Pi and Claude Code, write a notice into the chat when a background task has
ended. It shows as one row with the name and the result of the task, and the error below it when
the task failed. Choose the row to open the output of the task when it was saved in a file.

The arrow button in the top bar goes back to your last question, and with each click to the one
before it. A very narrow panel leaves the button out. To ask about a passage of the chat, select it
and choose **Quote in Message** in its menu. The text goes to the end of your message as a quote.
Both need Winc 0.4.408 or later.

A long chat shows its newest part. **Earlier messages** at the top shows the part before it,
and **Latest messages** goes back to the end.

When the agent offers commands, the placeholder of the input mentions `/`. Typing `/` at the start
of the input lists the matching commands above the input, those that start with the typed text
first. The list is a card of limited height that scrolls. Each command is one row that you can
choose anywhere, with its name and below it its whole description in muted text. The first match
is highlighted when the list opens and whenever the typed text changes. While the list shows,
**Up** and **Down** move the highlight and wrap around at the ends, and the highlighted row stays
in view. **Tab** or **Enter** replaces the input with `/` and the highlighted command followed by
a space, as choosing the row does, and **Enter** does not send. **Escape** closes the list until
you change the input. While the list is hidden, **Enter** sends the message. When more commands
match than are listed, the list ends with **Type to see more**.

## Images

Images that the agent sends, in a message or on a tool call, appear in the chat in the order they
arrive, between the text around them, and also when a past chat is loaded. Tool call images sit
below the tool row. PNG, JPEG, GIF, WebP and SVG images are drawn at their own size, scaled down to
the width of the panel. Other types and images over 3 MB (2 MB for SVG) are replaced by a muted
line such as **Image not shown: too large**. Winc keeps the images under a name and the page
refers to that name. A chat holds up to 32 MB of images, all chats together up to 60 MB, and when a new image does not fit the
oldest ones are dropped and show **Image not shown: image limit reached**. Images are also freed
when you close the chat and when no message or tool call shows them any
more.

When the agent says it accepts images, an attach button appears left of the dropdowns beside
**Send**. There are four ways to attach an image. Paste an image from the clipboard into the input.
Drag image files from the file manager or the file tree onto the input. Text files of the machine
that holds the folder are added like code when you drop them there, and other items add their path
to the text, relative to the folder. A dropped folder adds its path with a slash at the end, such as
`src/`, and a dropped editor tab adds its file. Folders, editor tabs and files of an SSH host need
Winc 0.4.408 or later. Choose the attach button to open the file chooser for PNG, JPEG, GIF and WebP
files, where several files can be chosen. Or right-click an image file in the file tree, or its tab,
and choose **Attach to Agent chat**. PNG, JPEG, GIF and WebP files up to 3 MB are accepted, up to 5
for one message. A file that is not an image of these types or is larger than 3 MB gets a short
notice, and the other files are still attached. A small preview with a remove button shows above the
input.

Each image gets a name at the caret of the input, such as `[Image 1]`, which you can move and write
about. An image leaves the message when you delete its name, and comes back when you undo that or
write the name again. The remove button takes the name out of the text too. **Send** numbers the
images from 1 again and sends the text and the images together. An image alone is enough. Images in
a queued message show below its text. The images you send show inside your message in the chat,
below its text. Agents that do not accept images get no attach button, and the menu entry says so in
a notice.

## Chat history

The history button in the top bar, available while the agent is ready, replaces the chat
with the heading **History**, a close button at the right end and the past chats of the current
agent and folder, newest first. They are grouped under **Today**, **Yesterday** and **Earlier**
by the local calendar day. Each shows its title in full, wrapped when it is long, with how long ago
it was in muted text below, and the open chat is highlighted. Without chats the view says **No chats
yet**. The list comes from the agent when it
can list its sessions. Otherwise it holds the chats
this plugin started, up to 50 for each agent, which are kept with their id, title, time, agent and
folder in the data folder of the plugin. A title is the one of the agent or the first message.

The folder button in the top bar lists the chats of all folders, up to 200, and shows only those of
the current folder again when you click it once more. A chat of another
folder shows the name of its folder before its time. When you choose one, Winc opens that folder
in the window and the chat goes on there, beside the chats that were open in it. While a chat of the
current folder is at work, the other folder opens in a new window instead. Only chats on the machine
that runs the agent are listed, so a folder on an SSH host, in WSL or in a container has its own
chats.

Choose a chat to load it. An empty chat makes room for it, and otherwise it opens in a new tab. A
chat that is already open in a tab is shown there. An agent that can load sessions replays the messages into the chat. The block of context that the
plugin adds to each message is left out of the replayed text. An
agent that can only resume sessions continues the chat without showing the earlier messages and
says so. If the agent can do neither, the view shows the first message with a note that this agent
cannot reopen chats and a **Back to history** button. If the agent cannot open the chat, the chat
starts empty with a notice that it is a new one. Replayed
file changes are shown on their tool calls but are not added to the list of changes under the
chat. **New chat** always opens a fresh session.

The pencil of a row gives the chat a name of your own, which its tab shows too. The name stays in the
plugin. Leave it empty to return to the title of the agent. An agent that stores titles also receives
the name as the title of the session, so that other programs list the chat under it.

While the agent works it may send a notice, which appears as a muted or colored line in the chat.
When it compacts the context, the chat shows the state of the compaction. Open that line to read the
summary that the agent keeps of the earlier messages.

The delete button of a row asks first, then removes the chat from the agent and from the list. A
chat that is open in a tab has the button dimmed, and the chats of an agent that lists its sessions
but cannot delete them have none.

## WSL, Docker and SSH workspaces

On Windows, opening a folder in WSL runs the agent, sign-in commands and terminals in the
distribution you selected in Winc. The plugin uses `wsl.exe` directly. No SSH server is required.
Install the tools your agent needs inside that distribution. Agent downloads are cached there
under `~/.cache/winc-agent/agents`.

When the workspace is a folder in a Docker container, the agent, sign-in commands and terminals run
in that container through `docker exec`, on this machine or on the SSH host of the container. The
container needs the same tools as an SSH host. Agents are cached inside it and are lost when it is
removed.

When the workspace is a folder on an SSH host, the agent runs on that host in that folder, so it
sees the project files and the tools there. The plugin starts the local `ssh` program for the host
as Winc shows it, which is an entry of `~/.ssh/config` or `user@host`, with an optional `:port`.
It never asks for a password or a host key and reuses the connection that Winc keeps open for the
folder when your settings leave connection sharing unset. On Windows `ssh` cannot share a
connection, so the host has to accept an SSH key that works without a prompt, also when Winc signed
in with a password. The panel shows **Connecting to** the host while it starts. Hosts must run Linux or macOS. For a Windows host the panel says that agents
cannot run there.

A program that is already installed on the host is used there, as on this machine. Other agents are
installed on the host, in `~/.cache/winc-agent/agents`, once for each version. A program
from the registry is downloaded there with `curl`, checked with `sha256sum` or `shasum` and
unpacked with `unzip` or `tar`, using the build for the system that `uname` reports. An npm
package is installed there with `npm` and starts without network access. A custom command runs on
the host as well. API key files are read on this machine, and the key reaches the agent through the
standard input of the connection, not through a command line. Programs on the host are found with
the `PATH` of its interactive login shell, so tools initialized in shell startup files, such as
Node.js installed with `fnm`, are available.

File reads of the agent use the files on the host and include the unsaved text of open documents.
Writes of the agent go to the file on the host. Winc lists the changes of local files only, so for
a host the plugin keeps its own list from these writes and from the diffs that the agent reports
on its tool calls. **Diff**, **Keep** and **Reject** work as for a folder on this machine, with one
difference. **Reject** deletes a file that the agent created for good, with `rm` on the host, and
only when the plugin saw that the file did not exist before and it has not changed since. Commands of the agent run in terminal tabs that start
`ssh` and run the command in the folder on the host. If the connection to the host is lost or
stalls, the agent ends and the chat shows the error with a **Reconnect** button.

## Agents and sign in

The agent does the signing in. After it starts, it may list sign in methods. The chat then shows
the heading **Sign in to** the agent and the methods as buttons, and the status dot says **Sign in
first**.

- An agent method, such as signing in with a ChatGPT or Google account, is started by the agent,
  usually in your browser. Wait for it to finish.
- A terminal method has a terminal icon and shows its command when you hover over the button. Choose the button to run it in a Winc terminal. When the command ends, the plugin starts the agent again. While it runs, the chat
  says to complete the sign in in the terminal. If the terminal cannot be opened, the error
  appears in the chat.

The list holds every agent of the registry that is published as a program or as an npm package,
except entries marked legacy. Popular agents appear first, followed by the rest in alphabetical
order. **Add custom…** stays below the list even when you search or scroll.
Agents that need `uvx`, such as fast-agent and
minion-code, are not listed. The plugin keeps the last registry in its own folder, so the list
appears at once and works offline, and it loads the registry and the icons again in the
background. Without a registry and without a network, the list holds Claude Code, Codex, Gemini
CLI and your custom agents.

| Agent | How it starts | Subscription | API billing |
| ----- | ------------- | ------------ | ----------- |
| Claude Code | The program from the registry. Where none exists for your system, such as Windows, the npm package | The Claude sign in method | The Anthropic Console method, or an Anthropic API key file |
| Codex | The npm package | The ChatGPT method | An OpenAI API key file and the API key method |
| Gemini CLI | The npm package | The Google sign in method | A Gemini API key file and the API key method |
| Other agents of the registry | The program or the npm package of the registry | The sign in methods of the agent | Up to the agent |
| Custom | The command saved in the panel | Up to the agent | Up to the agent |

### Custom agents

Choose **Add custom…** to run a command of your own. It must speak the Agent Client Protocol on
standard input and output. The panel shows a setup view with a **Command** box, an **Arguments** box
that takes one argument per line, an **Environment** box that takes one `KEY=VALUE` per line, and a
**Name** box. Without a name, the agent is called like the file of its command. **Save** stays
dimmed while the command is empty and starts a new agent. You can add as many as you like. They
show in the picker and match the search like the others, and are kept in the data folder of the
plugin. The environment variables go to the agent process on this machine and in SSH, WSL and
Docker workspaces; blank and invalid lines are left out, and a later name overrides an earlier one.

An empty chat shows the command as a muted line. The **Edit** button in the picker, and below the
command while the agent does not run, brings the setup view back. A new name keeps the chats, the
history and the chosen model. A different command, arguments or environment starts the agent of the
chat you are in again and ends that chat, as the note says. Other chats with the agent use it the
next time they connect.
**Remove** first asks, then forgets the agent and its history in the plugin and ends its chats.

### MCP servers

**MCP servers** below the list of agents shows the servers that every agent gets with a chat. The
gear opens `mcp.json` in the editor, in the format that other programs use:

```json
{
  "mcpServers": {
    "postgres": { "command": "npx", "args": ["-y", "some-server"], "env": { "DATABASE_URL": "${DATABASE_URL}" } },
    "issues": { "url": "https://example.com/mcp", "headers": { "Authorization": "Bearer ${file:~/.issues-token}" } }
  }
}
```

A server has a `command` with `args` and `env`, or a `url` with `headers`. The transport is HTTP
unless `type` is `sse`. `${NAME}` stands for a variable of the environment, `${NAME:-text}` for one
with a text for when it is not set, and `${file:path}` for the content of a file, so the file need
not hold secrets. The file is `~/.config/winc-agent/mcp.json`, on Windows
`%APPDATA%\winc-agent\mcp.json`.

The view checks each server when it opens and when the file changes, and shows the number of its
tools or that it failed. Servers with the transport `sse` are not checked. Choose a server to see
its command, its tools or the error, and a switch for each agent you have used. The switch at the
right turns it off for all agents. A server with an address that the agent does not support says so
and is left out. Changes apply to new chats, and **Reconnect** applies them to the open one.

The agent starts the programs, so for a folder on an SSH host, in WSL or in a container they run
there. An agent that cannot start a chat with the servers starts without them, and a notice says
why.

The server `winc` is part of the plugin. It lets agents read the active document with its
selections, a file with the changes that are not saved yet, the list of changes you have not kept
or rejected, and the paths of all folders in the window. It only reads, and only in the open folder.
On an SSH host, in WSL and in a container it runs as a `sh` script that uses the connection of the
plugin, so nothing is installed and no port is opened there.

### API keys

The plugin never stores a key. In the settings, choose a file that holds only the key. The plugin
reads the file each time it starts the agent and hands the key over in an environment variable of
the agent process: `ANTHROPIC_API_KEY` for Claude Code, `CODEX_API_KEY` for Codex and
`GEMINI_API_KEY` for Gemini CLI. Without a key file for Claude Code, `ANTHROPIC_API_KEY` is set to
empty, so a key from the environment is not used by accident.

## Installing agents

The plugin loads the list of agents from `cdn.agentclientprotocol.com` in the background, at most
once a day, and downloads the icon of each agent into the `.winc-agents/icons` folder inside the
plugin folder.
When the program of an agent, such as `opencode`, `codex`, `gemini` or `agy` for Antigravity, is already on the `PATH`, the
plugin uses that one, also when `npm install -g` put it there. An agent that speaks the protocol
itself starts at once and nothing is downloaded. Claude Code, Codex and pi need an adapter, which is an npm
package. The plugin then installs only the adapter and lets it run your `claude`, `codex` or `pi`,
so the sign in and the version are those you know from the terminal. A `claude` or `codex` that is
older than the adapter needs stays unused, and the plugin installs its own copy. If a program does not
connect, for example because it is too old, choose **Download and install** below **Reconnect** to use
a copy of the plugin instead.

Otherwise, the first time an agent that is a program starts, the plugin downloads the program with `curl`, checks
its SHA-256 against the list with `shasum`, `sha256sum` or `certutil`, and unpacks it with `tar`. The
plugin does not download a program that the list gives no SHA-256 for, such as Cursor. Install it yourself
and connect again.
The program is kept in the data folder of the plugin, together with the list and the choices the
plugin remembers. That folder is `~/.cache/winc-agent` on macOS and Linux and
`%LOCALAPPDATA%\winc-agent` on Windows, so it stays when the plugin is updated or removed. Agents
published as an npm package are installed once with `npm install` into their own folder there, and
the panel says so while it downloads. They start from that folder without `npx` and without
network access, and a newer version replaces the older one.

## Model and mode

Compact dropdowns below the input set the model, context window, thinking level, mode and sandbox
the agent offers, in that order. The lightning button near **Send** turns the fast mode of Claude Code and
Codex on and off for models that have one, which may cost more. Its icon is filled while fast mode
is on. When the model has more speeds, each click chooses the next one, and the icon shows two bolts
for the fastest. The dropdowns form one group on the left of the line with **Send**, or **Stop**
during a reply, at the right. Each shows only its current value, with the names of the agent in
full, and hovering over it shows its name and value, such as Mode: Manual, with the description of
the agent. A short description, such as the price of a model, also shows with the name in the menu.
The entry of the current value shows it in Winc 0.4.408 or later. The menus open upwards. With
more than 15 models the button lists them in a picker instead, where typing filters by name and
provider. A dropdown
is left out when the agent offers no choice for it. In a narrow panel the values are cut so that the
dropdowns stay in one line with **Send**. When the agent refuses a change, the chat says which
setting failed. The plugin remembers the model, the context window, the thinking level, the sandbox
and the speed
for each agent and applies them in the next session and again when you load a past chat. The mode
holds for one chat only, so a mode without permission questions never carries over. The sandbox of
Codebuddy chooses whether its shell commands run in the `sandbox-cli` isolation layer or with your
full user permissions.

For an agent without such a mode of its own, the mode dropdown ends with **Bypass**. The plugin then
allows each request of this chat once, also one that is waiting. A request to change the mode, or
one with several ways to allow it, still asks. An agent without modes gets a dropdown with **Ask**
and **Bypass**.

A ring beside **Send** shows how full the context of the chat is. It stays empty until the agent reports it. Hover
over it to see the tokens in use and the most that fit.

## Permissions and file changes

When the agent asks for permission, a card asks whether to **Allow** the agent to do something of
this kind, such as edit files or run a command. Below it stands the whole command or title as the
agent sent it, and the whole text that belongs to the request. When there is nothing else to show,
the card shows the raw input of the tool. A long text scrolls inside the card. For an edit the card
lists each file with its added and removed lines and a **Preview changes** button that opens the
texts of the tool call, never the file on disk. **Allow once** is the main button, **Deny** sits
next to it, and the other options follow with the wording of the agent, a long one on a row of its
own. When the agent
asks to change its mode, such as to leave the planning, the card has the title of the request and
every option keeps the wording of the agent. While a request waits, the status dot, the
placeholder of the input and an item in the status bar say that the agent waits for approval.

When an agent writes through Winc in a folder on this machine, the editor saves the change as one
undo step and creates any missing files and folders. Some agents write files themselves and report a diff on a tool call.
Both appear in the same list under the chat. A single changed file is one row with its name, its added and
removed lines and the **Keep** and **Reject** buttons. Choose the name to open the diff. Several files show **N files
changed**. Choose it to show one row per file. A row uses as much of the path as it takes to tell
files with the same name apart. Each chat lists the files that it
changed last. The changes of a chat that you close move to the chat that is shown next, and all are
cleared when the folder changes. A tool diff counts when the tool call finishes, so a file waiting for
permission or a denied edit is not listed. The plugin treats the texts of a tool diff as parts of
the file, not as the whole file, unless the diff has no old text.

Shell edits such as `sed -i` stay untracked when the agent reports no diff.

- The name of a file opens the text from before the agent first changed the file and the text now, side by
  side in a tab, which follows later edits when a reply ends. For a file the agent created, the
  left side is empty. For a change tracked only through tool diffs, the plugin reads the file when
  a tool call announces its edit, and shows that text when the reported edits lead from it to the
  current text. Otherwise it undoes the reported edits in the current text. If they no longer fit,
  the tab shows the reported texts instead.
- **Keep** accepts the file and removes it from the list.
- **Reject** puts the file back as it was before the agent changed it. A file the agent created is
  moved to the trash or deleted if no trash command is available. For a change tracked only
  through tool diffs, the plugin finds the earlier text as **Diff** does. If it cannot tell that
  text safely, or a created file differs in the saved or unsaved text, the plugin leaves the file
  in place and tells you. When you or a formatter change a file between two writes of the agent
  through Winc, the earlier write counts as kept, so **Reject** goes back to the text before the
  last write. When several chats changed a file, **Reject** undoes only the edits that the agent of
  this chat reported. When it reported none, the file is left in place if that would undo the
  changes of another chat.
- **Keep all** and **Reject all** sit below the rows of several files and do the same for every
  file in the list. **Reject all** first asks, in the list, whether to reject the changes to that
  many files. Rejecting never restores a file over later edits: when the text of a file that
  Winc tracks no longer matches what the agent last wrote through the plugin, the file is left in
  place with a notice.

File requests through the plugin are limited to the workspace and include unsaved text in open
documents. Each message that is not a command of the agent also tells the agent the active file and
the selection range, but not the contents.

## Terminals

Commands sent through the plugin run in Winc terminals. Each opens a tab in the terminal panel,
behind the tab you are in, and the tool call in the chat shows the command and the end of its
output. The agent can read the output, wait for the command, stop it and release the terminal.
Terminals that the agent no longer needs are released when the chat ends. A command that is still
running then stops, and its tab stays open.

The command line of the agent runs in `sh -c`, or in PowerShell on Windows, in the workspace folder
or in a folder inside it. Winc does not allow a command to set `PATH`, `HOME` or `USERPROFILE`, so
the plugin leaves them out of the variables the agent asks for. The terminal module of Winc has to
be turned on. If a terminal cannot be opened, the error appears in the chat and the agent gets an
error too.

For a folder on an SSH host, Winc can only open a terminal on this machine. The terminal then runs
`ssh` with the command, so the command runs in the folder on the host and the tab shows its output.

**Paste into terminal** in the details of a command puts its command line into a terminal that you
opened. When several are open, you choose one. The plugin does not press Enter, so nothing runs until
you do. It never pastes on a request of the agent.

## Settings

| Setting | Meaning |
| ------- | ------- |
| Anthropic API key file | A file with an Anthropic API key for Claude Code. |
| OpenAI API key file | A file with an OpenAI API key for Codex. |
| Gemini API key file | A file with a Gemini API key for Gemini CLI. |
| Concise chat | Leave out thoughts and tool calls. Off by default. |

## Requirements

- `curl` and `tar` on the `PATH`, and `shasum`, `sha256sum` or `certutil` to check downloads.
  macOS, Windows 10 and later, and most Linux systems include them.
- Node.js with `npm` for Codex, Gemini CLI and Claude Code on systems without a download of it.
  Install it from [nodejs.org](https://nodejs.org/en/download).
- A workspace folder, on this machine or on an SSH host. A host needs Linux or macOS, `sh`, `curl`
  and `tar` or `unzip` to download agents and `npm` for agents published as npm packages. This
  machine needs `ssh` for hosts.
- The terminal module of Winc, for the commands of the agent and for the sign in commands.

The plugin starts the agent programs and `npm` itself, so it asks for the permission to start
programs. It also asks for the permission to change files and for access to all files, because the
`ssh` terminals for a host start in the plugin folder, which is outside the workspace. The plugin
reads and writes files for an agent only inside the workspace folder. To paste a command
it asks for the permission to see the open terminals and paste into them. The agents run commands and
change files on your behalf under your account, so connect only agents you trust. What you type, and
the files the agent reads, go to the service of the agent.

The plugin runs as the native program `.winc-bin/winc-agent` (`.exe` on Windows) in the plugin
folder. To build it, run `cargo build --release` and copy `winc-agent` from `target/release` into
`.winc-bin`.
