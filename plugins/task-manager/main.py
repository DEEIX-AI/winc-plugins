"""Task Manager 插件主进程。

读取工作区的 `.winc/run.json`，在侧栏以「收藏夹 / 工作区」分组展示任务，支持运行（沿用终端面板
的输出）、收藏、查看终端、跳转到配置文件中的任务定义以及按名称筛选。

协议：LSP 风格的 Content-Length 帧，stdin / stdout 上收发 JSON-RPC 2.0 消息。
"""
import json
import os
import re
import shlex
import sys
import time

PLUGIN_ID = "winc.task-manager"
PAGE = "tasks"
DOUBLE_CLICK_SECONDS = 0.6

TEXT = {
    "zh-CN": {
        "favorites": "收藏夹",
        "workspace": "工作区",
        "run": "运行",
        "terminal": "查看终端",
        "favorite": "收藏",
        "unfavorite": "取消收藏",
        "goto": "转到文件",
        "refresh": "刷新",
        "filter": "筛选任务...",
        "empty": "在 .winc/run.json 的 configurations 中添加任务",
        "no_workspace": "请先打开一个工作区",
        "no_config": "找不到 .winc/run.json",
        "pick": "选择要运行的任务",
        "tip": "命令行：{line}\n工作目录：{cwd}{env}{deps}\n单击选中，双击运行",
        "run_tip": "运行「{name}」",
        "terminal_tip": "查看「{name}」的终端",
        "favorite_tip": "收藏「{name}」",
        "unfavorite_tip": "取消收藏「{name}」",
        "goto_tip": "在 .winc/run.json 中定位「{name}」",
        "refresh_tip": "重新读取 .winc/run.json",
    },
    "en-US": {
        "favorites": "Favorites",
        "workspace": "Workspace",
        "run": "Run",
        "terminal": "Show Terminal",
        "favorite": "Favorite",
        "unfavorite": "Unfavorite",
        "goto": "Go to File",
        "refresh": "Refresh",
        "filter": "Filter tasks...",
        "empty": "Add tasks under configurations in .winc/run.json",
        "no_workspace": "Open a workspace first",
        "no_config": ".winc/run.json not found",
        "pick": "Select a task to run",
        "tip": "Command: {line}\nCwd: {cwd}{env}{deps}\nClick to select, double-click to run",
        "run_tip": "Run \"{name}\"",
        "terminal_tip": "Show terminal of \"{name}\"",
        "favorite_tip": "Favorite \"{name}\"",
        "unfavorite_tip": "Unfavorite \"{name}\"",
        "goto_tip": "Reveal \"{name}\" in .winc/run.json",
        "refresh_tip": "Reload .winc/run.json",
    },
}

state = {
    "locale": "zh-CN",
    "workspace": None,
    "folders": [],
    "open": set(),
    "tasks": [],
    "favorites": [],
    "selected": None,
    "expanded": {"favorites": True, "workspace": True},
    "filter": "",
    "running": {},
    "terminal_tasks": {},
    "run_queue": [],
    "run_index": 0,
    "stage_remaining": 0,
    "last_click": (None, 0.0),
    "next_id": 1,
    "pending": {},
}


def tr(key, **kwargs):
    text = TEXT.get(state["locale"], TEXT["zh-CN"]).get(key, key)
    return text.format(**kwargs) if kwargs else text


# ---------------------------------------------------------------- 传输

def read_message():
    length = None
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        line = line.strip()
        if not line:
            break
        name, _, value = line.partition(b":")
        if name.lower() == b"content-length":
            try:
                length = int(value)
            except ValueError:
                return None
    if length is None:
        return None
    try:
        return json.loads(sys.stdin.buffer.read(length))
    except ValueError:
        return None


def send_raw(payload):
    body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()


def notify(method, params):
    send_raw({"jsonrpc": "2.0", "method": method, "params": params})


def request(method, params, then=None):
    rid = state["next_id"]
    state["next_id"] += 1
    if then is not None:
        state["pending"][rid] = then
    send_raw({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
    return rid


def reply(rid, result):
    send_raw({"jsonrpc": "2.0", "id": rid, "result": result})


def report(message, level="info"):
    notify("winc/notify", {"message": message, "level": level})


# ---------------------------------------------------------------- run.json 解析

def strip_comments(text):
    out = []
    i, n = 0, len(text)
    quote = None
    while i < n:
        c = text[i]
        if quote:
            out.append(c)
            if c == "\\" and i + 1 < n:
                out.append(text[i + 1])
                i += 2
                continue
            if c == quote:
                quote = None
            i += 1
            continue
        if c in ('"', "'"):
            quote = c
            out.append(c)
            i += 1
            continue
        if c == "/" and i + 1 < n and text[i + 1] == "/":
            while i < n and text[i] != "\n":
                out.append(" ")
                i += 1
            continue
        if c == "/" and i + 1 < n and text[i + 1] == "*":
            out.append("  ")
            i += 2
            while i < n and not (text[i] == "*" and i + 1 < n and text[i + 1] == "/"):
                out.append("\n" if text[i] == "\n" else " ")
                i += 1
            if i < n:
                out.append("  ")
                i += 2
            continue
        out.append(c)
        i += 1
    return "".join(out)


def strip_trailing_commas(text):
    out = []
    i, n = 0, len(text)
    quote = None
    while i < n:
        c = text[i]
        if quote:
            out.append(c)
            if c == "\\" and i + 1 < n:
                out.append(text[i + 1])
                i += 2
                continue
            if c == quote:
                quote = None
            i += 1
            continue
        if c in ('"', "'"):
            quote = c
            out.append(c)
            i += 1
            continue
        if c == ",":
            j = i + 1
            while j < n and text[j] in " \t\r\n":
                j += 1
            if j < n and text[j] in "]}":
                i += 1
                continue
        out.append(c)
        i += 1
    return "".join(out)


def parse_jsonc(text):
    return json.loads(strip_trailing_commas(strip_comments(text)))


def find_name_line(lines, name):
    pattern = re.compile(r'"name"\s*:\s*"' + re.escape(name) + r'"')
    for index, line in enumerate(lines, 1):
        if pattern.search(line):
            return index
    return 1


def run_config_path(root):
    return os.path.join(root, ".winc", "run.json")


def load_tasks(root):
    if not root:
        return []
    path = run_config_path(root)
    try:
        with open(path, "r", encoding="utf-8-sig") as handle:
            raw = handle.read()
    except OSError:
        return []
    try:
        data = parse_jsonc(raw)
    except ValueError:
        return []
    items = data.get("configurations") if isinstance(data, dict) else None
    if not isinstance(items, list):
        return []
    lines = raw.splitlines()
    tasks = []
    for item in items:
        if not isinstance(item, dict):
            continue
        name = item.get("name")
        command = item.get("command")
        if not isinstance(name, str) or not name.strip():
            continue
        if not isinstance(command, str) or not command.strip():
            continue
        args = item.get("args")
        args = [str(a) for a in args] if isinstance(args, list) else []
        cwd = item.get("cwd") if isinstance(item.get("cwd"), str) and item["cwd"].strip() else None
        env = item.get("env") if isinstance(item.get("env"), dict) else {}
        env = {str(k): str(v) for k, v in env.items()}
        deps = item.get("depends_on")
        deps = [str(d) for d in deps if isinstance(d, str)] if isinstance(deps, list) else []
        tasks.append({
            "name": name.strip(),
            "command": command.strip(),
            "args": args,
            "cwd": cwd,
            "env": env,
            "depends_on": deps,
            "depends_order": "sequence" if item.get("depends_order") == "sequence" else "parallel",
            "line": find_name_line(lines, name.strip()),
        })
    return tasks


# ---------------------------------------------------------------- 收藏与配置

def favorites_path():
    if os.name == "nt":
        base = os.environ.get("APPDATA") or os.path.expanduser("~")
    else:
        base = os.environ.get("XDG_CONFIG_HOME") or os.path.join(os.path.expanduser("~"), ".config")
    return os.path.join(base, "winc", "task-manager", "favorites.json")


def load_state():
    expanded = {"favorites": True, "workspace": True}
    try:
        with open(favorites_path(), "r", encoding="utf-8") as handle:
            data = json.load(handle)
    except (OSError, ValueError):
        return [], expanded
    if not isinstance(data, dict):
        return [], expanded
    favorites = []
    if isinstance(data.get("favorites"), list):
        favorites = [str(n) for n in data["favorites"] if isinstance(n, str)]
    else:
        for value in data.values():
            if isinstance(value, list):
                for name in value:
                    if isinstance(name, str) and name not in favorites:
                        favorites.append(name)
    saved_expanded = data.get("expanded")
    if isinstance(saved_expanded, dict):
        for group in ("favorites", "workspace"):
            if isinstance(saved_expanded.get(group), bool):
                expanded[group] = saved_expanded[group]
    return favorites, expanded


def save_state():
    path = favorites_path()
    data = {"favorites": state["favorites"], "expanded": state["expanded"]}
    try:
        directory = os.path.dirname(path)
        os.makedirs(directory, exist_ok=True)
        temp = path + ".tmp"
        with open(temp, "w", encoding="utf-8") as handle:
            json.dump(data, handle, ensure_ascii=False, indent=2)
        os.replace(temp, path)
    except OSError:
        pass


def winc_config_path():
    if os.name == "nt":
        base = os.environ.get("APPDATA")
        return os.path.join(base, "winc", "config.json") if base else None
    base = os.environ.get("XDG_CONFIG_HOME") or os.path.join(os.path.expanduser("~"), ".config")
    return os.path.join(base, "winc", "config.json")


def shell_words():
    shell = None
    path = winc_config_path()
    if path and os.path.isfile(path):
        try:
            with open(path, "r", encoding="utf-8-sig") as handle:
                config = json.loads(strip_trailing_commas(strip_comments(handle.read())))
            terminal = config.get("terminal") if isinstance(config, dict) else None
            value = terminal.get("shell") if isinstance(terminal, dict) else None
            if isinstance(value, dict):
                value = value.get("windows" if os.name == "nt" else "default")
            if isinstance(value, str) and value.strip():
                shell = value.strip()
        except (OSError, ValueError):
            pass
    words = []
    if shell:
        try:
            words = shlex.split(shell, posix=os.name != "nt")
            words = [w.strip('"') for w in words if w.strip('"')]
        except ValueError:
            words = []
    return words or (["cmd.exe"] if os.name == "nt" else ["/bin/sh"])


def quote_arg(arg):
    if os.name == "nt":
        return '"' + arg.replace('"', '\\"') + '"' if any(c in arg for c in ' \t"&|<>^') else arg
    return shlex.quote(arg)


def command_line(task):
    line = task["command"]
    if task["args"]:
        line += " " + " ".join(quote_arg(a) for a in task["args"])
    return line


def split_env(env):
    clean = {}
    inline = {}
    for key, value in env.items():
        if not key or "=" in key or "\0" in key or "\0" in value or len(value) > 32768:
            continue
        if key.upper() in ("PATH", "HOME", "USERPROFILE"):
            inline[key] = value
        else:
            clean[key] = value
    return clean, inline


def terminal_params(task):
    words = shell_words()
    program = os.path.basename(words[0]).lower()
    line = command_line(task)
    clean_env, inline_env = split_env(task["env"])
    if inline_env:
        if os.name == "nt" and ("cmd" in program or "powershell" in program or "pwsh" in program):
            prefix = " && ".join('set "%s=%s"' % (k, v) for k, v in inline_env.items()) + " && "
            line = prefix + line
        else:
            prefix = " ".join("%s=%s" % (k, quote_arg(v)) for k, v in inline_env.items())
            line = prefix + " " + line
    if os.name == "nt":
        if "cmd" in program:
            argv = words + ["/d", "/s", "/c", '"' + line + '"']
        elif "powershell" in program or "pwsh" in program:
            argv = words + ["-NoLogo", "-Command", line]
        else:
            argv = words + ["-c", line]
    else:
        argv = words + ["-c", line]
    root = state["workspace"]
    cwd = root
    if task["cwd"]:
        cwd = task["cwd"] if os.path.isabs(task["cwd"]) else os.path.normpath(os.path.join(root, task["cwd"]))
    params = {
        "argv": argv,
        "cwd": {"path": cwd},
        "title": "Task: " + task["name"],
        "show": True,
    }
    if clean_env:
        params["env"] = clean_env
    return params


def resolve_plan(configs, target):
    by_name = {c["name"]: c for c in configs}
    visiting, done, stages = [], {}, []

    def visit(name, min_stage):
        if name in visiting:
            raise ValueError("dependency cycle")
        if name in done:
            return done[name]
        cfg = by_name.get(name)
        if cfg is None:
            raise ValueError("missing task: " + name)
        visiting.append(name)
        deps_end = None
        cursor = min_stage
        sequence = cfg["depends_order"] == "sequence"
        for dep in cfg["depends_on"]:
            start = cursor if sequence else min_stage
            end = visit(dep, start)
            if end is not None:
                deps_end = end if deps_end is None else max(deps_end, end)
                if sequence:
                    cursor = end + 1
        visiting.pop()
        finished = None
        if cfg["command"]:
            stage = max(min_stage, deps_end + 1) if deps_end is not None else min_stage
            while len(stages) <= stage:
                stages.append([])
            stages[stage].append(cfg)
            finished = stage
        done[name] = finished
        return finished

    visit(target, 0)
    return [stage for stage in stages if stage]


# ---------------------------------------------------------------- 动作

def task_by_name(name):
    for task in state["tasks"]:
        if task["name"] == name:
            return task
    return None


def task_from_item(item):
    if isinstance(item, str):
        for prefix in ("fav:", "ws:"):
            if item.startswith(prefix):
                return item[len(prefix):]
    return None


def selected_name():
    return task_from_item(state["selected"])


def toggle_favorite(name):
    if name in state["favorites"]:
        state["favorites"].remove(name)
    else:
        state["favorites"].append(name)
    save_state()
    render_all()


def go_to_file(name):
    root = state["workspace"]
    if not root:
        report(tr("no_workspace"), "warning")
        return
    task = task_by_name(name)
    path = run_config_path(root)
    if not os.path.isfile(path):
        report(tr("no_config"), "warning")
        return
    notify("winc/openFile", {"path": path, "line": task["line"] if task else 1})


def show_terminal(name):
    tid = state["running"].get(name)
    if tid is not None:
        notify("winc/showTerminal", {"id": tid})
    else:
        report(tr("terminal_tip", name=name), "info")


def stage_done():
    state["stage_remaining"] -= 1
    if state["stage_remaining"] > 0:
        return
    state["run_index"] += 1
    if state["run_index"] < len(state["run_queue"]):
        run_next_stage()
    else:
        state["run_queue"] = []
        render_tree()


def on_wait(tid, _reply=None, _error=None):
    state["terminal_tasks"].pop(tid, None)
    for name, active in list(state["running"].items()):
        if active == tid:
            state["running"].pop(name, None)
    stage_done()
    render_toolbar()


def on_open(task, reply, error):
    if error or not isinstance(reply, dict) or "id" not in reply:
        report("%s: %s" % (task["name"], error or "openTerminal"), "error")
        stage_done()
        render_tree()
        return
    tid = reply["id"]
    state["running"][task["name"]] = tid
    state["terminal_tasks"][tid] = task["name"]
    request("winc/waitTerminal", {"id": tid}, then=lambda r, e, t=tid: on_wait(t, r, e))
    render_toolbar()
    render_tree()


def run_next_stage():
    stage = state["run_queue"][state["run_index"]]
    runnable = [task for task in stage if task["command"]]
    if not runnable:
        state["stage_remaining"] = 1
        stage_done()
        return
    state["stage_remaining"] = len(runnable)
    for task in runnable:
        request("winc/openTerminal", terminal_params(task),
                then=lambda r, e, t=task: on_open(t, r, e))


def run_task(name):
    task = task_by_name(name)
    if task is None:
        return
    if not state["workspace"]:
        report(tr("no_workspace"), "warning")
        return
    try:
        stages = resolve_plan(state["tasks"], name)
    except ValueError as error:
        report(str(error), "error")
        return
    if not stages:
        report(tr("no_config"), "warning")
        return
    state["run_queue"] = stages
    state["run_index"] = 0
    run_next_stage()


def pick_task():
    if not state["tasks"]:
        report(tr("no_config"), "warning")
        return
    items = [{"label": t["name"], "detail": command_line(t)} for t in state["tasks"]]

    def chosen(reply, error):
        if error or not isinstance(reply, dict):
            return
        index = reply.get("index")
        if isinstance(index, int) and 0 <= index < len(state["tasks"]):
            run_task(state["tasks"][index]["name"])

    request("winc/showPick", {"title": tr("pick"), "items": items}, then=chosen)


def refresh():
    state["tasks"] = load_tasks(state["workspace"])
    favorites, expanded = load_state()
    state["favorites"] = favorites
    state["expanded"] = expanded
    names = {t["name"] for t in state["tasks"]}
    if task_from_item(state["selected"]) not in names:
        state["selected"] = None
    state["favorites"] = [n for n in state["favorites"] if n in names]
    render_all()


# ---------------------------------------------------------------- 界面

def icon_button(btn_id, label, icon, tip, disabled=False):
    node = {
        "type": "button",
        "id": btn_id,
        "text": label,
        "icon": icon,
        "compact": True,
        "subtle": True,
        "tooltip": tip,
    }
    if disabled:
        node["disabled"] = True
    return node


def toolbar_node():
    name = selected_name()
    favorite = name in state["favorites"] if name else False
    star = "icons/star-filled.svg" if favorite else "icons/star.svg"
    children = [
        icon_button("run", tr("run"), "winc:run",
                    tr("run_tip", name=name) if name else tr("run"), not name),
        icon_button("showterm", tr("terminal"), "winc:terminal",
                    tr("terminal_tip", name=name) if name else tr("terminal"), not name),
        icon_button("favorite", tr("unfavorite" if favorite else "favorite"), star,
                    tr("unfavorite_tip" if favorite else "favorite_tip", name=name) if name else tr("favorite"),
                    not name),
        icon_button("goto", tr("goto"), "winc:file",
                    tr("goto_tip", name=name) if name else tr("goto"), not name),
        icon_button("refresh", tr("refresh"), "winc:refresh", tr("refresh_tip")),
    ]
    return {"type": "box", "id": "toolbar", "direction": "row", "gap": 2, "children": children}


def task_tip(task):
    cwd = task["cwd"] or "."
    env = ""
    if task["env"]:
        env = "\nEnv: " + ", ".join("%s=%s" % item for item in task["env"].items())
    deps = ""
    if task["depends_on"]:
        deps = "\nDepends on: " + ", ".join(task["depends_on"])
    return tr("tip", line=command_line(task), cwd=cwd, env=env, deps=deps)


def tree_node():
    keyword = state["filter"].strip().lower()
    visible = [t for t in state["tasks"]
               if not keyword or keyword in t["name"].lower() or keyword in t["command"].lower()]
    items = []

    def entry(task, group):
        return {
            "id": group + ":" + task["name"],
            "text": task["name"],
            "tooltip": task_tip(task),
        }

    favorites = [entry(t, "fav") for t in visible if t["name"] in state["favorites"]]
    group_fav = {
        "id": "group:favorites",
        "text": tr("favorites"),
        "icon": "winc:folder",
        "expandable": True,
        "expanded": state["expanded"]["favorites"],
        "items": favorites,
    }
    if favorites:
        group_fav["count"] = len(favorites)
    items.append(group_fav)

    group_ws = {
        "id": "group:workspace",
        "text": tr("workspace"),
        "icon": "winc:folder",
        "expandable": True,
        "expanded": state["expanded"]["workspace"],
        "count": len(visible),
        "items": [entry(t, "ws") for t in visible],
    }
    items.append(group_ws)
    return {"type": "tree", "id": "task-tree", "selected": state["selected"], "items": items}


def filter_node():
    return {
        "type": "input",
        "id": "filter",
        "placeholder": tr("filter"),
        "value": state["filter"],
    }


def render_all():
    for page in state["open"]:
        nodes = [
            toolbar_node(),
            filter_node(),
            {"type": "separator"},
            tree_node(),
        ]
        if not state["tasks"]:
            nodes.append({"type": "text", "text": tr("empty"), "muted": True})
        send_raw({
            "jsonrpc": "2.0",
            "method": "winc/render",
            "params": {"page": page, "nodes": nodes},
        })


def render_toolbar():
    node = toolbar_node()
    for page in state["open"]:
        notify("winc/update", {"page": page, "id": "toolbar", "node": node})


def render_tree():
    node = tree_node()
    for page in state["open"]:
        notify("winc/update", {"page": page, "id": "task-tree", "node": node})


def declare_commands():
    notify("winc/setCommands", {"commands": [
        {"id": "run-task", "title": "Task Manager: Run Task..."},
        {"id": "refresh-tasks", "title": "Task Manager: Refresh Tasks"},
    ]})


# ---------------------------------------------------------------- 消息分发

def handle_click(params):
    page = params.get("page")
    btn_id = params.get("id")
    item = params.get("item")

    name = task_from_item(item)
    if name is not None:
        now = time.monotonic()
        previous, at = state["last_click"]
        state["last_click"] = (item, now)
        state["selected"] = item
        if previous == item and now - at < DOUBLE_CLICK_SECONDS:
            render_tree()
            run_task(name)
        else:
            render_toolbar()
            render_tree()
        return

    if not isinstance(btn_id, str):
        return
    if btn_id == "run":
        name = selected_name()
        if name:
            run_task(name)
    elif btn_id == "showterm":
        name = selected_name()
        if name:
            show_terminal(name)
    elif btn_id == "favorite":
        name = selected_name()
        if name:
            toggle_favorite(name)
    elif btn_id == "goto":
        name = selected_name()
        if name:
            go_to_file(name)
    elif btn_id == "refresh":
        refresh()


def handle_change(params):
    prop = params.get("property")
    value = params.get("value")
    btn_id = params.get("id")
    if btn_id == "filter" and prop == "value" and isinstance(value, str):
        state["filter"] = value
        render_tree()
        return
    item = params.get("item")
    if prop == "expanded" and item in ("group:favorites", "group:workspace") and isinstance(value, bool):
        state["expanded"][item[6:]] = value
        save_state()
        return
    if prop == "selected" and task_from_item(value) is not None:
        state["selected"] = value
        render_toolbar()


def handle_message(message):
    method = message.get("method")
    params = message.get("params") or {}
    if "id" in message and method is None:
        callback = state["pending"].pop(message["id"], None)
        if callback:
            callback(message.get("result"), message.get("error"))
        return

    if method == "winc/initialize":
        state["locale"] = params.get("locale", "zh-CN")
        workspace = params.get("workspace")
        state["workspace"] = workspace.get("path") if isinstance(workspace, dict) else None
        folders = params.get("folders")
        state["folders"] = folders if isinstance(folders, list) else []
        refresh()
        declare_commands()
        notify("winc/watchFiles", {"patterns": [".winc/run.json"]})
    elif method in ("winc/settingsChanged", "winc/workspaceChanged", "winc/foldersChanged", "winc/filesChanged"):
        workspace = params.get("workspace")
        if method == "winc/workspaceChanged":
            state["workspace"] = workspace.get("path") if isinstance(workspace, dict) else None
        refresh()
    elif method == "winc/pageOpened":
        page = params.get("page")
        if isinstance(page, str):
            state["open"].add(page)
            render_all()
    elif method == "winc/pageClosed":
        state["open"].discard(params.get("page"))
    elif method == "winc/click":
        handle_click(params)
    elif method == "winc/change":
        handle_change(params)
    elif method in ("winc/input", "winc/submit"):
        if params.get("id") == "filter" and isinstance(params.get("value"), str):
            state["filter"] = params["value"]
            render_tree()
    elif method == "winc/command":
        cid = params.get("id")
        if cid == "run-task":
            pick_task()
        elif cid == "refresh-tasks":
            refresh()
    elif method == "winc/terminalExited":
        tid = params.get("id")
        if tid in state["terminal_tasks"]:
            on_wait(tid)
    elif method == "winc/exit":
        return True
    return False


def main():
    while True:
        message = read_message()
        if message is None or handle_message(message):
            return


main()
