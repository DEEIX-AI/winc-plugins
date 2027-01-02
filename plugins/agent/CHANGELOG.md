# Changelog

## 1.13.0

- The history can list the chats of all folders with the folder button in its top bar. Choose a chat of another folder to open that folder and go on with the chat there.
- In the history, the time of a chat has its own line, the open chat is highlighted, and the buttons of a row line up with those of the top bar.

## 1.12.0

- The name you give a chat also becomes its title in agents that store titles, such as Claude and Codex.
- Notices of the agent appear as a line of their own.
- A compaction of the context shows its state in one line, which opens to the summary.

## 1.11.0

- Choose the sandbox of agents that offer one, such as Codebuddy, in a dropdown after the mode.

## 1.10.0

- Open the chats in an editor tab with the arrows button in the top bar, and move them back to the panel. Needs Winc 0.4.408 or later.

## 1.9.0

- Quote selected text of the chat in the message from its menu.
- Go back through your questions with a button in the top bar.
- Say whether Node.js or only npm is missing, and find `npm.exe` on Windows.
- Added code, files and images get their name at the caret of the input instead of the end of the text.
- Drag folders onto the input to add their path, such as `src/`, and editor tabs to add their file.
- The menu of a dropdown shows the description of the current value too, such as the price of a model.
- The titles of the tabs and the values of the dropdowns fit the panel with a larger interface font.
- Restore options that only the remembered model offers.
- Quotes, the button for your questions, names at the caret, dropped folders and tabs, the description of the current value and the fit to the font need Winc 0.4.408 or later.

## 1.8.0

- **Up** in the empty input brings back your last message, and again the ones before it. **Down** goes to the newer ones and back to the empty input.
- Custom agents have an **Environment** box that takes one `KEY=VALUE` per line. The variables also reach agents in SSH, WSL and Docker workspaces.
- Drag files from a folder on an SSH host onto the input to add them. This needs a Winc version after 0.4.0.
- Agents end together with Winc on macOS and Linux, also when Winc ends the plugin at once.

## 1.7.0

- Guide a running reply. **Add to the current reply** on a queued message gives it to the agent without stopping the work. Claude, Codex and OpenCode support this.
- The empty input shows the message that the agent suggests to send next. **Tab** puts it into the input, and you send it. Claude suggests messages from the second reply on.
- Answer questions of the agent with buttons, type another answer or skip the question.
- **Stop and send** on a queued message has the stop icon.

## 1.6.0

- Agents in a folder on an SSH host, in WSL or in a container can use the MCP server `winc` too: the open document, files with their unsaved text, the pending changes and the folders of the window.
- Your messages have a frame, so they stand out from the replies.
- The **Thinking** line stays while a reply arrives, so the chat no longer moves up and down.

## 1.5.0

- Close the last chat too. The agent ends and the picker shows, and the next agent starts a new chat.
- An agent chosen in the picker continues its last chat of the folder. In a chat opened with **New chat** it starts a new one.
- Rename chats in the history. The name shows on the tab too.
- The dropdowns below the input stay in one line with **Send** in a narrow panel.
- The MCP server `winc` tells agents which folder its tools cover and how to find the other folders of the window. The view of the servers says when the folder is not on this machine.

## 1.4.0

- The tabs with chats that were open come back when you open the folder again.
- Name added code in the text as `[main.rs:12-30]`, which you can move and write about. The code leaves the message when you delete its name and comes back with it.
- Delete past chats from the history, for agents that can delete them.
- The mode dropdown ends with **Bypass** for agents without such a mode. It allows each request of this chat once and is never remembered. A request to change the mode still asks.
- The arrow of a tool row shows that it has details, and the concise chat names the current tool call.
- The MCP server `winc` lists all folders of the window.
- Open links to files that agents write as `file://` addresses.
- Find Node.js on an SSH host when a shell startup file sets it up, such as with `fnm`.
- A past chat no longer shows the content of the files that were added to a message.

## 1.3.0

- Show the notices about ended background tasks, which agents such as Pi and Claude Code write into a message, as a row with the name and the result. Choose the row to open the output.
- Name an attached image in the text as `[Image 1]`. The image leaves the message when you delete its name and comes back with it.
- Add a view of the MCP servers below the list of agents. The servers of one `mcp.json` go to every agent, each can be switched off for all agents or for one, and a check shows the tools or the error.
- Add the MCP server `winc`, with which agents read the open document, unsaved text and pending changes of a folder on this machine.

## 1.2.0

- Use the program that is already installed for every agent, on this machine, on an SSH host, in WSL and in a container. Codex and Claude Code install only the adapter and run your own `codex` and `claude` when these are new enough. An agent that `npm install -g` put on the `PATH`, such as Gemini CLI, starts at once.
- Show the description of the agent before it is installed, and say when only the adapter is missing, so an adapter such as **pi ACP** is not mistaken for the `pi` program.
- An agent without a checksum in the registry, such as Cursor, starts when it is installed. Otherwise the panel says to install it.
- Add several custom agents with a name, a command and arguments. They show in the picker and the search, and can be changed and removed. The saved custom command stays.
- The picker lists the agents you have used first.
- Write a message while the agent starts, asks you to sign in or has failed. The draft stays in the input until the agent is ready.
- **Add selection to Agent chat** puts the file and line of the caret, such as `src/main.rs:42`, into the input when nothing is selected.
- Show the description of an option, such as the credits of a model, in its dropdown and tooltip.
- A lightning button beside **Send** changes the speed of the model, such as the fast mode of Claude Code and Codex, when it has more than one.
- A ring beside **Send** shows how full the context of the chat is, and is empty until the agent reports it.
- Add the setting **Concise chat**, which leaves out thoughts and tool calls.
- Show the diff of a tool call for a file outside the folder.
- End the agent on an SSH host when the connection closes.
- Update a long reply less often while it is written, which lowers the CPU use of Winc.
- Shorten the chosen model and mode below the input. The provider shows in the menu and the tooltip.
- Find Antigravity CLI under the name `agy`, and leave out programs of Windows in a WSL folder.
- Show the number of changed files beside **Keep all**, which opens the list of them. It was missing.
- The input looks the same after connecting and after closing the list of agents.
- **Keep** removes a file from the list that only the agent reported, also when Winc no longer tracks it.

## 1.1.1

- Run agents, sign-in commands and terminals inside the WSL distribution or the Docker container of the folder. Both were taken for an SSH host before.

## 1.1.0

- Start the program of an agent that is already on the `PATH` instead of asking for a download. **Download and install** stays below **Reconnect** when that program does not connect.
- Find programs that npm installed as `.cmd` files on Windows, also for a custom command without an extension.
- **Reconnect** after a failed download asks before it downloads again.

## 1.0.0

- Add an Agent panel beside the editor that chats with coding agents over the Agent Client Protocol: the agents of the registry that start from a program or an npm package, and a custom command. A picker with a close button, a search box and one clickable row of equal height for each agent lists popular agents first and keeps **Custom** below a separator. Rows show the icon, the name, a check for the current agent and the muted remark **Needs Node.js** when it applies. **Up**, **Down**, **Enter** and **Escape** work in the search box. The plugin keeps the last registry for offline use. Custom asks for its command and arguments in the panel and stores them in the data folder of the plugin.
- Download the program of an agent from the Agent Client Protocol registry, check its SHA-256 and unpack it into the data folder of the plugin, which stays when the plugin is updated. Agents published as an npm package are installed once with npm into that folder, with a progress step while they download, and start from there without network access.
- Show the sign in methods of the agent as buttons. Methods that need a terminal show their command on hover and run it in a Winc terminal, then start the agent again when it ends.
- Ask for the agent the first time the panel opens. Later start the agent when the panel opens and when another agent is picked, with a short reason, **Details** and a **Reconnect** button when it cannot start. Sending a message after the agent program has ended starts it again first.
- Show the icon of the agent, large and faded in its brand colour, in the empty chat.
- Stream the replies as Markdown and show thoughts, tool calls with their status, plans and the diffs of tool calls. A **Thinking** line with moving dots shows while the agent has sent nothing yet, between tool calls and whenever it goes quiet.
- Keep several chats open as tabs, each with its own agent, draft and changes. The others go on working, and their tabs say when they work or wait for you.
- Show each subagent of the agent as one row with its name, its status and, while it works, its latest step. The row opens a view of its task, tool calls and answer, where it can be stopped alone. Its permission requests name it and show at the end of the chat.
- Send with **Enter** and start a new line with **Shift+Enter**. Messages typed while the agent works are queued, with the buttons **Stop and send** and **Remove**. **Stop and send** cancels the current reply and sends the message, a reply that ends normally is followed by the queued messages in order, and after **Stop** the messages that are left say **Not sent**.
- List the commands the agent offers above the input when it starts with `/`, one clickable row for each, and insert the chosen one. **Up** and **Down** move the highlight, **Tab** and **Enter** insert the highlighted command, and **Escape** closes the list until the input changes.
- Run the agent on the SSH host when the workspace is a folder on one, through `ssh`, with agents installed in a cache folder on the host, reads and writes of the host files, a list of changes kept from these writes and from the diffs the agent reports, and commands in `ssh` terminals. **Reject** permanently deletes a file that the agent created there. A lost or stalled connection shows an error with **Reconnect**.
- List the past chats of the agent and folder from the history button, from the agent or from the chats the plugin started, and load one with the session methods of the agent.
- Choose the model, thinking level and mode in compact dropdowns beside **Send**, left out when the agent offers no choice. The model and the thinking level are remembered for each agent, the mode holds for one chat. The thought of a streaming reply shows moving dots in its title.
- Answer the permission requests of the agent in a card with the whole command, text or input of the request, **Allow once**, **Deny**, the other options of the agent and **Preview changes** for the edits. An item in the status bar shows that a request waits.
- Give the agent the unsaved text of open documents. File writes of the agent go through the editor buffers and are saved at once as one undo step, and the agent does not wait for the user.
- List the files the agent changed under the chat, while it works and after, with the diff, Keep and Reject for each file and Keep all and Reject all. Reject all asks first, and no file is restored over later edits.
- Run the commands of the agent in Winc terminals and show each command with the end of its output on the tool call. **Paste into terminal** puts a command into a terminal of the user without running it.
- Pass an API key from a key file to Claude Code, Codex or Gemini CLI. The plugin does not store keys.
- Show the images the agent sends in messages, on tool calls and in loaded chats, in order with the text. Winc stores them under a name, skips unsupported types and images over 3 MB with a muted line, keeps at most 32 MB per chat and frees them when nothing shows them.
- Attach PNG, JPEG, GIF and WebP images to a message for agents that accept images, by pasting them into the input, dropping files on it, choosing files in the system file chooser from an attach button, or with the **Attach to Agent chat** entry of the file tree and tab menus. A file that is not a supported image or is over 3 MB gets a short notice. Small previews with a remove button show above the input, up to 5 images of 3 MB each, and the images of a sent message show inside its card in the chat.
- Add the selected code to the next message with the **Add selection to Agent chat** entry of the editor menu, or with **Alt+Cmd+I** on macOS and **Ctrl+Alt+I** on Linux and Windows. Each selection shows as a `file:12-30` row with a remove button above the input, and the message can be sent without other text. The agent receives the selected text with its file and lines as an embedded resource, or as text when it takes no embedded context. Up to 8 selections of 64 KiB each and 256 KiB together fit in a message, and the sent message shows their labels in its card.
- English and Simplified Chinese interface text.
