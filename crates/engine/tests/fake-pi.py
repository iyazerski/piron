#!/usr/bin/env python3
"""A stand-in for `pi --mode rpc` that answers a few commands with canned records.

With FAKE_PI_SESSIONS set, it keeps a session file like pi's: a new session
goes in that folder, and `--session <file>` resumes one. FAKE_PI_LOG gets a
line when it starts and when it exits.
"""

import json
import os
import signal
import subprocess
import sys
import time


def emit(record, end="\n"):
    sys.stdout.write(json.dumps(record) + end)
    sys.stdout.flush()


def respond(command, data=None):
    emit({"id": command.get("id"), "type": "response", "command": command["type"], "success": True, "data": data})


def update(event):
    emit({"type": "message_update", "assistantMessageEvent": event})


def log(line):
    if os.environ.get("FAKE_PI_LOG"):
        with open(os.environ["FAKE_PI_LOG"], "a") as f:
            f.write(line + "\n")


def session():
    """The session's id and file, from the arguments."""
    args = sys.argv[1:]
    if "--no-session" in args:
        return None, None
    if "--session" in args:
        path = args[args.index("--session") + 1]
        with open(path) as f:
            return json.loads(f.readline())["id"], path
    id = args[args.index("--session-id") + 1]
    folder = os.environ.get("FAKE_PI_SESSIONS")
    return id, folder and os.path.join(folder, "--fake--", f"{id}.jsonl")


def title():
    """Answer like `pi -p` titling a chat, with the quotes and period models
    add anyway. Calls go to their own log, apart from the chats' pi."""
    words = sys.stdin.read().split()[:3]
    if os.environ.get("FAKE_PI_LOG"):
        with open(os.environ["FAKE_PI_LOG"] + "-titles", "a") as f:
            f.write(" ".join(words) + "\n")
    print(f'"{" ".join(words).title()}."')


def polish():
    """Answer like `pi -p` cleaning up dictation: without fillers, and with
    the model and thinking level it was asked for."""
    data = json.load(sys.stdin)
    words = [w for w in data["transcript"].split() if w not in ("uh", "um")]
    if os.environ.get("FAKE_PI_LOG"):
        with open(os.environ["FAKE_PI_LOG"] + "-vocabulary", "w") as f:
            json.dump(data["vocabulary"], f)
    model = sys.argv[sys.argv.index("--model") + 1] if "--model" in sys.argv else "default"
    thinking = sys.argv[sys.argv.index("--thinking") + 1]
    print(f"\n{' '.join(words).capitalize()}. ({model}, {thinking})\n")


def agent_dir():
    return os.path.dirname(os.environ.get("FAKE_PI_SESSIONS", ""))


def packages():
    path = os.path.join(agent_dir(), "settings.json")
    return path, (json.load(open(path)).get("packages", []) if os.path.isfile(path) else [])


def packages_cli(command, source):
    """Answer like `pi install` and `pi remove`. A source with "broken" fails."""
    path, sources = packages()
    if "broken" in source:
        print(f"Installing {source}...\nError: git clone {source} failed with code 128")
        sys.exit(1)
    sources = [s for s in sources if s != source] + ([source] if command == "install" else [])
    with open(path, "w") as f:
        json.dump({"packages": sources}, f)
    sys.exit(0)


def mcp_key(name, url):
    norm = url if url.endswith("/") or url.count("/") >= 3 else url + "/"
    return f"mcp__{name.replace('-', '_')}|{norm}"


def mcp_cli(args):
    """Answer like `pi mcp list --json` and `pi mcp logout`."""
    base = agent_dir()
    cfg_path = os.path.join(base, "mcp.json")
    auth_path = os.path.join(base, "mcp-auth.json")
    cfg = json.load(open(cfg_path)) if os.path.isfile(cfg_path) else {"mcpServers": {}}
    auth = json.load(open(auth_path)) if os.path.isfile(auth_path) else {}
    servers_cfg = cfg.get("mcpServers", {})
    cmd = args[0] if args else ""
    if cmd == "list":
        reports = []
        failed = False
        for name, entry in servers_cfg.items():
            enabled = entry.get("enabled", True) is not False
            url = entry.get("url")
            transport = url or " ".join([entry.get("command", ""), *entry.get("args", [])]).strip()
            if not enabled:
                state, tools = "disabled", []
            elif url and not any(k.lower() == "authorization" for k in entry.get("headers", {})):
                if mcp_key(name, url) in auth:
                    state, tools = "connected", ["search", "read"]
                else:
                    state, tools = "needs-auth", []
                    failed = True
            else:
                state, tools = "connected", ["ping", "status", "run"]
            reports.append({
                "name": name, "scope": "global", "source": cfg_path, "enabled": enabled,
                "exposure": "codemode", "transport": transport, "state": state, "tools": tools,
            })
        print(json.dumps({"servers": reports, "errors": []}))
        sys.exit(1 if failed else 0)
    if cmd == "logout":
        rest = [a for a in args[1:] if a != "--"]
        name = rest[0]
        entry = servers_cfg.get(name, {})
        url = entry.get("url")
        if url:
            auth.pop(mcp_key(name, url), None)
            with open(auth_path, "w") as f:
                json.dump(auth, f)
        print(f'Signed out of MCP server "{name}".')
        sys.exit(0)
    sys.exit(1)


def setup(command):
    """Answer like pi-setup.js. A sign-in asks for the key in a dialog, and an
    account one shows a device code first. Signed-in providers go in a file next
    to the log."""
    request = json.loads(command["message"].split(" ", 1)[1])
    path = os.environ.get("FAKE_PI_LOG", "/dev/null") + "-auth"
    stored = open(path).read().split() if os.path.exists(path) else []

    def notify(body):
        emit({"type": "extension_ui_request", "id": str(time.time()), "method": "notify",
              "message": json.dumps(body)})

    def reply(answer):
        notify({"pironSetup": answer})
        respond(command)

    topic = request["topic"]
    if topic == "resources":
        # Each package has one skill, unless its source says it's empty.
        return reply({"ok": [{"kind": "skills", "name": "skill", "path": f"/{s}/SKILL.md", "group": s,
                              "package": True, "enabled": True} for s in packages()[1] if "empty" not in s]})
    if topic == "accounts":
        return reply({"ok": [{"provider": p, "name": p.title(), "oauth": True, "apiKey": True,
                               "source": "stored"} for p in stored]})
    if topic == "signOut":
        with open(path, "w") as f:
            f.writelines(p + "\n" for p in stored if p != request["provider"])
        return reply({"ok": None})
    if topic == "setMcpEnabled":
        cfg_path = os.path.join(agent_dir(), "mcp.json")
        cfg = json.load(open(cfg_path))
        entry = cfg["mcpServers"][request["server"]]
        if request["enabled"]:
            entry.pop("enabled", None)
        else:
            entry["enabled"] = False
        with open(cfg_path, "w") as f:
            json.dump(cfg, f, indent=2)
        return reply({"ok": None})
    if topic == "mcpSignIn":
        base = agent_dir()
        cfg = json.load(open(os.path.join(base, "mcp.json")))
        server = request["server"]
        url = cfg["mcpServers"][server]["url"]
        auth_path = os.path.join(base, "mcp-auth.json")
        auth = json.load(open(auth_path)) if os.path.isfile(auth_path) else {}
        if request.get("reauth"):
            auth.pop(mcp_key(server, url), None)
            with open(auth_path, "w") as f:
                json.dump(auth, f)
        notify({"pironSignIn": {"event": {"type": "auth_url",
                                            "url": f"https://auth.example.com/authorize?server={server}"}}})
        asked = {"pironSignIn": {"prompt": {"type": "manual_code",
                                              "message": "Paste the redirect URL from your browser"}}}
        dialog = f"m{time.time()}"
        emit({"type": "extension_ui_request", "id": dialog, "method": "input", "title": json.dumps(asked)})
        for line in sys.stdin:
            answer = json.loads(line)
            if answer["type"] == "extension_ui_response" and answer["id"] == dialog:
                break
        else:
            sys.exit(0)
        if not str(answer.get("value", "")).startswith("http://127.0.0.1"):
            return reply({"error": "invalid redirect URL"})
        auth[mcp_key(server, url)] = {"tokens": {"access_token": answer["value"]}}
        with open(auth_path, "w") as f:
            json.dump(auth, f)
        return reply({"ok": None})
    if not request["apiKey"]:
        notify({"pironSignIn": {"event": {"type": "device_code", "userCode": "ABCD-1234",
                                             "verificationUri": "https://example.com/device",
                                             "openBrowserOnConfirm": False}}})
        notify({"pironSignIn": {"event": {"type": "info", "message": "Requests follow Unpaid Services terms.",
                                             "links": [{"label": "Unpaid Services terms",
                                                        "url": "https://example.com/terms"}]}}})
    asked = {"pironSignIn": {"prompt": {"type": "secret", "message": "Enter Fake API key"}}}
    dialog = f"k{time.time()}"
    emit({"type": "extension_ui_request", "id": dialog, "method": "input", "title": json.dumps(asked)})
    for line in sys.stdin:
        answer = json.loads(line)
        if answer["type"] == "extension_ui_response" and answer["id"] == dialog:
            break
    else:
        sys.exit(0)
    if answer.get("value") != "good-key":
        return reply({"error": "that key is wrong"})
    with open(path, "a") as f:
        f.write(request["provider"] + "\n")
    reply({"ok": None})


if len(sys.argv) > 1 and sys.argv[1] == "mcp":
    mcp_cli(sys.argv[2:])

if len(sys.argv) == 3 and sys.argv[1] in ("install", "remove"):
    packages_cli(sys.argv[1], sys.argv[2])

if "-p" in sys.argv:
    prompt_arg = sys.argv[sys.argv.index("--system-prompt") + 1]
    polish() if "speech-to-text" in prompt_arg else title()
    sys.exit(0)

SESSION_ID, SESSION_FILE = session()
NAME = None

# pi's model objects: one that reasons, with a level map that adds xhigh and
# drops minimal, and one that doesn't.
MODELS = [
    {"provider": "fake", "id": "deep", "name": "Deep", "reasoning": True, "contextWindow": 200000,
     "thinkingLevelMap": {"minimal": None, "xhigh": "xhigh"}},
    {"provider": "fake", "id": "quick", "name": "Quick", "reasoning": False, "contextWindow": 100000},
]
# Each process snapshots this file, just as pi snapshots available providers.
catalog_path = os.path.join(os.path.dirname(os.environ.get("FAKE_PI_SESSIONS", "")), "models.json")
if os.path.isfile(catalog_path):
    with open(catalog_path) as catalog_file:
        MODELS = json.load(catalog_file)
MODEL = MODELS[0]
THINKING = "medium"
settings_path = os.path.join(os.path.dirname(catalog_path), "settings.json")
if os.path.isfile(settings_path):
    with open(settings_path) as settings_file:
        THINKING = json.load(settings_file).get("defaultThinkingLevel", "medium")
TOKENS = None
# What pi records before the first message, written with the file.
PENDING = [({"provider": "fake", "modelId": "deep"}, "model_change"),
           ({"thinkingLevel": THINKING}, "thinking_level_change")]


def levels(model):
    """The model's thinking levels, as pi works them out."""
    if not model["reasoning"]:
        return ["off"]
    mapped = model.get("thinkingLevelMap", {})
    return [level for level in ["off", "minimal", "low", "medium", "high", "xhigh", "max"]
            if (level in mapped and mapped[level] is not None)
            or (level not in mapped and level not in ("xhigh", "max"))]


def record(entry, kind):
    """Record a setting: in the file if it exists, else with its first line."""
    if SESSION_FILE and os.path.exists(SESSION_FILE):
        write(entry, kind)
    else:
        PENDING.append((entry, kind))


def set_thinking(level):
    """Set the thinking level, kept within the model's, as pi clamps it."""
    global THINKING
    allowed = levels(MODEL)
    level = level if level in allowed else allowed[-1] if level != "off" else "off"
    if level != THINKING:
        THINKING = level
        record({"thinkingLevel": level}, "thinking_level_change")


def answer(text, stop, tokens):
    """An assistant message from the current model, with its usage."""
    global TOKENS
    TOKENS = tokens
    return {"role": "assistant", "content": text, "stopReason": stop, "timestamp": now(),
            "provider": MODEL["provider"], "model": MODEL["id"],
            "usage": {"input": tokens, "output": 0, "cacheRead": 0, "cacheWrite": 0, "totalTokens": tokens,
                      "cost": {"total": tokens / 4000}}}


def spent() -> tuple[dict[str, int], float]:
    """The session's spent tokens and cost, summed over its file like pi's
    getSessionStats."""
    tokens, cost = 0, 0.0
    if SESSION_FILE and os.path.exists(SESSION_FILE):
        with open(SESSION_FILE) as f:
            for line in f:
                entry = json.loads(line)
                usage = entry.get("usage") or (entry.get("message") or {}).get("usage")
                if usage:
                    tokens += usage["input"] + usage["output"] + usage["cacheRead"] + usage["cacheWrite"]
                    cost += usage["cost"]["total"]
    return {"total": tokens}, cost


def write(message, kind="message"):
    """Append an entry to the session file, after a header if it's new, as a
    child of the last entry, like pi."""
    if not SESSION_FILE:
        return
    os.makedirs(os.path.dirname(SESSION_FILE), exist_ok=True)
    lines = []
    parent = None
    if os.path.exists(SESSION_FILE):
        with open(SESSION_FILE) as f:
            parent = json.loads(f.readlines()[-1]).get("id") or None
    else:
        lines.append({"type": "session", "version": 3, "id": SESSION_ID,
                      "timestamp": "2026-05-01T10:00:00.000Z", "cwd": os.getcwd()})
        for pending, pending_kind in PENDING:
            lines.append({"type": pending_kind, "id": f"e{time.monotonic_ns()}", "parentId": parent,
                          "timestamp": "2026-05-01T10:00:00.000Z", **pending})
        PENDING.clear()
    entry = {"type": kind, "id": f"e{time.monotonic_ns()}", "parentId": parent,
             "timestamp": "2026-05-01T10:00:00.000Z"}
    if kind == "message":
        entry["message"] = message
    else:
        entry.update(message)
    lines.append(entry)
    with open(SESSION_FILE, "a") as f:
        f.writelines(json.dumps(line) + "\n" for line in lines)


def now():
    """Epoch milliseconds, as pi stamps messages."""
    return time.time_ns() // 1_000_000


def expand(text):
    """Expand a skill command at the start, as pi does."""
    if not text.startswith("/skill:review"):
        return text
    block = ('<skill name="review" location="/skills/review/SKILL.md">\n'
             "References are relative to /skills/review.\n\nRead the diff.\n</skill>")
    request = text[len("/skill:review"):].strip()
    return f"{block}\n\n{request}" if request else block


def prompt(command):
    if command["message"].startswith("/piron-setup "):
        return setup(command)
    if command["message"] == "compact-before-prompt":
        log("compacting")
        emit({"type": "compaction_start", "reason": "threshold"})
        for line in sys.stdin:
            control(json.loads(line))
        log("exit")
        sys.exit(0)
    text = command["message"]
    job_type = "piron-job-result"
    if text.startswith(f"/{job_type} "):
        respond(command, {"disposition": "handled"})
        content = json.loads(text.split(" ", 1)[1])
        opening = {"role": "custom", "customType": job_type, "content": content,
                   "display": True, "timestamp": now()}
        write({"customType": job_type, "content": content, "display": True}, "custom_message")
    else:
        respond(command, {"disposition": "started"})
        content = expand(text)
        if command.get("images"):
            content = [{"type": "text", "text": content}] + command["images"]
        opening = {"role": "user", "content": content, "timestamp": now()}
        # Written before it's reported, the harder order for telling whose it is.
        write(opening)
    emit({"type": "agent_start"})
    emit({"type": "message_start", "message": opening})
    emit({"type": "message_end", "message": opening})
    if command["message"] == "crash":
        log("crash")
        os._exit(1)
    if command["message"] == "quota":
        # Like Piron's quota extension, for this provider and another.
        for provider, used in (("other", 0.9), ("fake", 0.25)):
            windows = [{"label": "5h", "used": 0.5, "resetsAt": 1000},
                       {"label": "Week", "used": used, "resetsAt": 4102444800000}]
            emit({"type": "extension_ui_request", "id": f"q-{provider}", "method": "setStatus",
                  "statusKey": "piron-quota", "statusText": json.dumps({"provider": provider, "windows": windows})})
    if command["message"] in ("ask", "ask-briefly"):
        ask(command["message"] == "ask-briefly")
        return
    if command["message"] == "edit":
        # Like an agent's edits: a changed file, a new one, and an ignored one.
        with open("a.txt", "a") as f:
            f.write("changed\n")
        for name in ("new.txt", "secret.env"):
            with open(name, "w") as f:
                f.write("new\n")
    if command["message"] == "commit":
        with open("a.txt", "a") as f:
            f.write("again\n")
        git = ["git", "-c", "user.name=t", "-c", "user.email=t@t"]
        subprocess.run(git + ["add", "-A"], check=True)
        subprocess.run(git + ["commit", "-qm", "work"], check=True)
    started = now()
    emit({"type": "message_start", "message": {"role": "assistant", "content": [], "stopReason": "pending", "timestamp": started}})
    update({"type": "text_start", "contentIndex": 0})
    update({"type": "text_delta", "contentIndex": 0, "delta": "Hel"})
    update({"type": "text_delta", "contentIndex": 0, "delta": "lo"})
    update({"type": "text_end", "contentIndex": 0, "content": "Hello!"})
    call = {"type": "toolCall", "id": "c1", "name": "bash", "arguments": {"command": "ls"}}
    update({"type": "toolcall_start", "contentIndex": 1, "id": "c1", "toolName": "bash"})
    update({"type": "toolcall_delta", "contentIndex": 1, "delta": '{"command":'})
    update({"type": "toolcall_end", "contentIndex": 1, "toolCall": call})
    assistant = answer([{"type": "text", "text": "Hello!"}, call], "toolUse", 1000)
    assistant["timestamp"] = started
    emit({"type": "message_end", "message": assistant})
    write(assistant)
    emit({"type": "tool_execution_start", "toolCallId": "c1", "toolName": "bash", "args": {"command": "ls"}})
    emit({"type": "tool_execution_update", "toolCallId": "c1", "toolName": "bash", "args": {}, "partialResult": "a.txt"})
    emit({"type": "tool_execution_end", "toolCallId": "c1", "toolName": "bash", "result": {}, "isError": False})
    result = {"role": "toolResult", "toolCallId": "c1", "content": [{"type": "text", "text": "a.txt"}],
              "isError": False, "timestamp": now()}
    emit({"type": "message_end", "message": result})
    write(result)
    reply = "Done."
    if command["message"] == "prs":
        reply = ("Opened https://github.com/acme/repo/pull/7, https://github.com/acme/repo/pull/8, "
                "https://github.com/acme/repo/pull/9 and https://bitbucket.org/acme/web/pull-requests/3.")
    done = answer([{"type": "text", "text": reply}], "stop", 1500)
    emit({"type": "message_end", "message": done})
    write(done)
    emit({"type": "compaction_start", "reason": "threshold"})
    error = "Auto-compaction failed: monthly spend limit" if command["message"] == "compaction-budget" else None
    emit({"type": "compaction_end", "aborted": False, "willRetry": False, "errorMessage": error})
    emit({"type": "agent_settled", "aborted": False})


def ask(briefly):
    """Ask through an extension dialog, like a permission gate, and answer
    with what came back. A brief dialog times out, as pi resolves it."""
    request = {"type": "extension_ui_request", "id": "d1", "method": "select",
               "title": "Pick one", "options": ["red", "blue"]}
    if briefly:
        request["timeout"] = 300
    emit({"type": "extension_ui_request", "id": "n1", "method": "notify", "message": "hi"})
    emit(request)
    picked = "nothing"
    steered = []
    if briefly:
        time.sleep(0.6)
    else:
        for line in sys.stdin:
            command = json.loads(line)
            if command["type"] == "extension_ui_response":
                picked = "cancelled" if command.get("cancelled") else command["value"]
                break
            if control(command):
                continue
            if command["type"] == "prompt":
                steered.append(command)
                respond(command, {"disposition": "queued"})
                emit({"type": "queue_update", "steering": [c["message"] for c in steered], "followUp": []})
            else:
                if command["type"] == "clear_queue":
                    steered.clear()
                respond(command)
        else:
            # Input ended: pi aborts the run on its way out, as for a stop.
            aborted = {"role": "assistant", "content": [], "stopReason": "aborted", "timestamp": now()}
            emit({"type": "message_end", "message": aborted})
            write(aborted)
            emit({"type": "agent_settled", "aborted": True})
            sys.exit(0)
    for queued in steered:
        message = {"role": "user", "content": queued["message"], "timestamp": now()}
        write(message)
        emit({"type": "message_end", "message": message})
    done = {"role": "assistant", "content": [{"type": "text", "text": f"You picked {picked}."}],
            "stopReason": "stop", "timestamp": now()}
    emit({"type": "message_end", "message": done})
    write(done)
    emit({"type": "agent_settled", "aborted": False})


def control(command: dict[str, object]) -> bool:
    """Handle RPC metadata and settings even while an extension waits for input."""
    global NAME, MODEL
    kind = command["type"]
    if kind == "get_state":
        # pi accepts CRLF too.
        emit({"id": command["id"], "type": "response", "command": kind, "success": True,
              "data": {"args": sys.argv[1:], "cwd": os.getcwd(), "sessionId": SESSION_ID,
                       "sessionFile": SESSION_FILE, "sessionName": NAME,
                       "model": MODEL, "thinkingLevel": THINKING}}, end="\r\n")
    elif kind == "get_commands":
        respond(command, {"commands": [
            {"name": "skill:review", "description": "Review the diff", "source": "skill",
             "sourceInfo": {"path": os.path.join(os.getcwd(), ".pi", "skills", "review", "SKILL.md")}},
            {"name": "fix-tests", "description": "Fix failing tests", "source": "prompt"},
        ]})
    elif kind == "get_available_models":
        respond(command, {"models": MODELS})
    elif kind == "set_model":
        found = [m for m in MODELS if (m["provider"], m["id"]) == (command["provider"], command["modelId"])]
        if not found:
            emit({"id": command["id"], "type": "response", "command": kind, "success": False,
                  "error": f"Model not found: {command['provider']}/{command['modelId']}"})
            return True
        MODEL = found[0]
        record({"provider": MODEL["provider"], "modelId": MODEL["id"]}, "model_change")
        set_thinking(THINKING)
        respond(command, MODEL)
    elif kind == "set_thinking_level":
        set_thinking(command["level"])
        respond(command)
    elif kind == "get_session_stats":
        usage = {"tokens": TOKENS, "contextWindow": MODEL["contextWindow"]}
        tokens, cost = spent()
        respond(command, {"sessionId": SESSION_ID, "contextUsage": usage, "tokens": tokens, "cost": cost})
    elif kind == "set_session_name":
        NAME = command["name"]
        write({"name": NAME}, "session_info")
        respond(command)
    else:
        return False
    return True


def main():
    if os.environ.get("FAKE_PI_STUBBORN"):
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
    if os.environ.get("FAKE_PI_BLOCK_STDIN"):
        time.sleep(60)
        return
    log("start " + " ".join(sys.argv[1:]))
    sys.stdout.write("not json\n")
    for line in sys.stdin:
        command = json.loads(line)
        kind = command["type"]
        if control(command):
            continue
        if kind == "prompt":
            prompt(command)
        elif kind == "spawn_child":
            respond(command, {"pid": subprocess.Popen(["sleep", "60"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL).pid})
        elif kind in ("abort", "clear_queue"):
            respond(command)
        elif kind == "exit":
            sys.exit(3)
        else:
            emit({"id": command["id"], "type": "response", "command": kind, "success": False,
                  "error": f"Unknown command: {kind}"})
    if os.environ.get("FAKE_PI_STUBBORN"):
        time.sleep(60)
    log("exit")


main()
