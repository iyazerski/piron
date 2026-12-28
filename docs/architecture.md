# Architecture

How Piron fits together, and the rules that hold across modules. Module details live in the code. pi behavior Piron depends on is in [pi.md](pi.md), the phone link in [relay.md](relay.md), and resource limits in [performance.md](performance.md).

## Scope

A Mac app for pi only, and an alternative to pi's terminal UI: it aims for the same features and controls, through pi's RPC mode. Chats grouped by project, a main window, a quick window on a global shortcut, and a phone web app through a self-hosted relay. No other agents, Piron accounts, sync, terminals, or worktrees.

Linux and WSL skip input idle checks. Native Windows uses user-scoped DPAPI for phone links and checks input in the current session. Computer use requires a macOS or native Windows engine on the user's desktop. Windows recommends native execution on first launch and keeps existing WSL installations on WSL. The choice is fixed for the process lifetime. Native mode never probes or starts WSL. The desktop starts a Windows engine child, with its own index under the app state folder's `native` directory. It uses Windows pi sessions, not those in WSL. Linux installs updates outside the app.

## Processes

```
 phone ──HTTPS──▶ relay ◀──WebSocket── engine ◀──socket── app (main + quick window)
                                         │
                                         ├── pi --mode rpc  (one per active chat)
                                         ├── pi -p          (titles)
                                         ├── sten           (dictation, on demand)
                                         └── git            (turn changes)
```

- **Engine** (`piron engine`): a launchd job with no UI. It owns the pi processes, the index, settings, turn changes, and the relay link. It's a separate process so agents and the phone keep working when the app quits, crashes, or updates.
  - Its plist is `engine.plist` in the state folder, not in `~/Library/LaunchAgents`. The app loads it for the login session on each start. So nothing starts at login unless **Open at login** is on.
  - launchd's environment is bare, so the engine reads the login shell's (`$SHELL -i -l -c env`, 10 s limit), as VS Code does. Without that, pi wouldn't see the tools, API keys, and proxy settings a terminal does.
- **App**: one process for both windows. It's an accessory app, with a Dock icon only while the main window is open. `app.lock` keeps a second copy from fighting over the shortcut on macOS and Linux. On Windows, Rune's single-instance handoff forwards another launch to the running app and restores the main window. Its identity is scoped to the canonical state folder, so development state doesn't activate the installed app. The Store app owns an opt-in Windows startup task that passes `--hidden` to the desktop. Windows, not the selected engine, owns its enabled state. The macOS login item runs `open -g -a Piron.app --args --hidden` through LaunchServices, so opening the app later reaches the running copy.
- **Relay** (`relay`): a small server the user hosts. It routes sealed messages it can't read.

`piron-engine` decides when to start or stop a process, queue a message, or take a snapshot. `piron-pi` interprets RPC records and session files. `piron-git` reads the working tree and stores diffs. `piron-relay-client` owns phone links and authenticated transport. These three crates depend on neither the engine nor each other. The engine decides which tools a phone can call, what chat data to send and when to notify. The engine must finish the initial snapshot before it sends the prompt.

The desktop app captures microphone audio. The engine owns the Sten child, so native Windows and WSL use separate workers and model stores. Only a desktop setting can opt in to the shared model download. Audio and project terms go over private pipes, never through pi. The worker exits after 60 seconds idle or when disabled. A development run (`PIRON_DIR` set, or outside a bundle) leaves the installed engine's job and login item alone.

On Linux and in WSL, the app runs `piron connect`, which joins its stdin and stdout to `engine.sock`, and first starts the engine in its own process group if nothing answers. `engine.lock` keeps a second engine from starting and records its PID and version so `piron connect` replaces an older engine after an upgrade. The Windows app runs the same command in the selected WSL distribution with `wsl.exe`, so it needs no open port, and the socket's 0600 mode stays the only access check. Paths in the API are the engine's, so the Windows app maps project folders in both directions with `wslpath`, refuses folders in another distribution, and doesn't open individual files inside WSL.

## Sources of truth

| Data | Where | Owner |
|---|---|---|
| Transcript, cwd, model, thinking level, title | pi's session files, `~/.pi/agent/sessions/**.jsonl` | pi |
| Index: one row per session | `index.json` in the state folder | engine |
| Turn changes | `changes/<session id>/` in the state folder | engine |
| Settings | `settings.json` in the state folder | engine; the app changes them through it |
| UI state (seen turns, window frames, accent, shortcut) | `ui.json` in the state folder | app |
| App errors and panics, rotated at 1 MB | `app.log` and `app.old.log` in the state folder | app |
| Attached images | `~/.pi/agent/attachments/<session id>/` | engine |

The state folder is `~/Library/Application Support/Piron` on macOS, `$XDG_STATE_HOME/piron` (`~/.local/state/piron`) on Linux, and `%LOCALAPPDATA%\Piron` for the Windows app's `ui.json` and logs.

pi's session files are the only chat history. Piron never keeps a second transcript store. Its index is a cache that can be rebuilt from the files, except for the "interrupted by the engine" mark.

Piron changes sessions only through pi (`prompt`, `set_session_name`, and so on). Moving a chat is the one exception, since pi has no move RPC: with the chat's pi stopped, the engine copies the file into the destination folder with a new header `cwd`, then removes the old copies. It never overwrites a destination file.

### Reading session files

- The transcript is the path from the current leaf (the last entry appended) back to the root, following `parentId`. It's never "every `message` entry", because `/tree` leaves old branches in the file.
- Anything keyed by an entry id is keyed by session id and entry id together, because forks copy entries with their ids.
- Files are append-only, so the index parses only complete lines after its saved offset. A file that got smaller or changed its header is parsed again from the start. Parsing streams line by line, so a large file never sits in memory whole.
- FSEvents and inotify are hints, not logs. On start, and whenever they report dropped events, the engine compares every file's size and mtime with the index. inotify also misses files written into a new folder before its watch begins, so a new folder does the same.

### Projects

A project is a session's `cwd`, as is, the way pi groups sessions. The git root gave the same groups on real data, but it costs a git call per folder. Chats in the home folder or a Piron scratch folder go under **No project**. A chat whose folder is gone is read-only, because pi's RPC mode refuses to open it.

## pi processes

- A process starts only when a chat needs pi: sending, changing the model, or listing skills. Reading a transcript reads the file.
- A new chat starts pi with `--session-id <uuid>`, so Piron knows the id up front. It stays a draft until the first prompt, because pi writes the file only then.
- An idle chat's pi is stopped after 5 minutes by closing its stdin, unless a question is open. A restart costs about 270 ms, while a loaded pi holds up to ~300 MB, so this is the biggest memory saving.
- A pi that crashes takes its process group with it, so its tools stop changing files. A clean exit leaves background jobs alone, as a terminal pi does.
- `runtime.json` records each pi's pid, start time, session, and whether a run is in flight. After an engine restart, the engine kills those processes before any new pi can write to the session, and marks in-flight runs as interrupted.
- Calls that change one chat (title, rename, model) go through one queue per chat, so they can't overtake each other.

### Live view

pi reports messages before writing them, and its events carry no entry ids. So during a run the engine keeps a live tail built from events. The transcript is the file's path, then the tail messages the file doesn't have yet, matched by role, `timestamp`, and `toolCallId`. Custom messages match by type and a content fingerprint because pi gives their saved entries new timestamps. The tail is dropped when the run settles. It keeps no tool output or image data.

Clients subscribe to a chat's feed. The first frame resets the page. Later frames carry only new or changed messages, at most every 150 ms (200 ms over the relay). Changes in between merge, so a slow client gets the latest state, not a backlog. Pages are anchored on their first message, not a count from the end, so loaded history stays in place as new messages come.

### Sessions open elsewhere

pi doesn't lock session files. A second pi appends from its own stale leaf, so the file branches. The engine detects this by remembering the timestamps of user messages its own pi reported. A newest user message it didn't report was written by another pi. Then the engine stops its own pi, shows **Open in another pi**, and disables sending until **Take over**. Sending never turns back on by itself, since a terminal pi can run a long tool call without writing anything.

An idle terminal pi writes nothing, so this can't catch it. The real fix is an advisory lock in pi itself.

### Titles

Titles come from the sidecar model through `pi -p` with no session, tools, user extensions, skills, or context files. The engine stores a title with `set_session_name` only if the session still has no name. It never replaces a title set by a person or by pi. Setting a title doesn't count as activity, so it doesn't move a chat up the list.

### Agent tools

Piron's pi extensions live in `extensions/` and ship as one JS file each in `Contents/Resources/pi`. The engine passes the ones turned on in Settings to each chat's pi with `--extension`, and replaces `PIRON_EXTENSION_CONFIG` with a single JSON snapshot on every launch. The login shell cannot override `PIRON_*` launch settings. Tool settings take effect when pi next starts. The context window is refreshed before prompts, between tool steps, and before background job continuations.

- Piron's extensions stay out of pi's own setup, so a terminal pi doesn't load them. Settings that are pi's own, such as sign-in or which skills load, change pi's setup as pi's terminal UI would, so a terminal pi sees them too.
- Codemode only filters tool declarations in provider requests, not pi’s active tools. Nested calls still go through pi’s hooks. Pi passes `tool_call` a copy of the arguments, keeping Piron’s helpers out of saved scripts.
- The script’s file and shell helpers are guidance, not a permission boundary. Function source lives in pi’s branch-scoped Codemode store. Only an explicit `use(name)` evaluates it, inside pi’s sandbox, never in the extension host.
- The sidecar and the second-opinion reviewer load only Piron's context window extension. A GUI subagent also loads `gui.js` in its role mode, which adds no subagent tools. So no child can start another.
- Web access installs `pi-web-access` via `pi install` only after the user confirms, and toggles it in pi's own settings so terminal pi sees the same state.
- Browser and computer use install browse or Cua Driver only after the user confirms. In direct mode, the default, each chat's pi connects to their MCP servers when it starts. These are thin proxies to one shared process per tool. In subagent mode, only a subagent starts them, when a task needs one.
- On Linux and in WSL, browse pairs with a code that the app shows, because in WSL the browser is on Windows, where browse can't find or open it. The extension there reaches browse's relay on `127.0.0.1:19988` inside WSL through WSL's localhost forwarding.

## Background jobs

Jobs belong to the engine and the originating chat, not to a Pi process or window. Running commands and hooks use one timeout, and results keep a bounded output tail in memory. The engine stops jobs on shutdown and reaps recorded jobs after a crash. It never reruns them or their hooks automatically.

While the job is running, the originating chat can change notifications and continuations, but not commands, hooks or deadlines. Completion takes the latest delivery settings under the same lock that closes updates.

At most one shell hook runs. It follows the main command's exit status. A timeout or cancellation does not start a hook. Notices and continuations follow the combined outcome, so a failed success hook triggers failure delivery without running a second hook. Cancellation suppresses both. User notices contain the job title and outcomes, not the commands or output. A continuation waits for the chat to be idle and does not overtake queued user messages. Stop clears pending continuations and prevents older jobs from resuming the chat. Pi persists delivered results as custom messages, not user prompts. The phone cannot call the job tool.

## Turn changes

A run, not pi's `turn_start`, is the unit of a diff: everything from the prompt that starts it until pi settles, including steering messages. The engine snapshots the working tree before it forwards the prompt and again when the run settles, so no tool can change a file before the first snapshot.

The snapshots span the run, not background work that outlives it. Snapshots must never change the user's repository. They use a temporary copy of the index (`GIT_INDEX_FILE`) and a private object store with the repo's objects as an alternate. They add only the paths `git status` names, so a large repo costs about one `git status`. `.gitignore` is respected, which keeps ignored secrets out. Changed blobs are copied into the chat's own store, so diffs survive commits and later edits.

## Engine API

On Unix the app talks to the engine over a Unix socket (`engine.sock`, mode 0600) with JSON lines: calls with an `id`, and subscriptions that push changes. Pushing instead of polling keeps hidden windows at 0% CPU. The phone calls the same tools through the relay, but the engine allows only the phone's subset, and it checks that itself, not the relay.

## Releases

The native Windows engine serves the desktop over inherited pipes and exits on EOF. Pi extensions reach the same API through an owner-only, local named pipe with a fresh name per engine. Job Objects stop pi and background command trees when their handles close, so recovery marks interrupted turns without signalling old PIDs.

The Windows MSIX package carries both Linux engine architectures, built without the default `desktop` feature so WSL doesn't need GUI libraries. Setup changes only the current user's Piron files in the approved WSL distribution, not pi, its settings, or its sessions. The app connects only to a matching engine version. Piron pins the selected distribution for all commands, independently of WSL's default. Selecting a distribution does not grant consent to install or upgrade the engine. The bundled Linux binary resolves pi in the same login environment for setup and execution.

Chat import can read across the Windows/WSL boundary only from the desktop. A WSL engine can scan the current Windows profile. A native engine reads a distribution only after the user selects it for import. This does not change the engine distribution or authorize an installation. Imported sessions belong to the active engine, and their IDs depend on the harness and original session ID, not the source environment.

Windows is distributed exclusively through the Microsoft Store, which signs the package and manages updates. The app never checks GitHub releases for Windows updates and opens the engine archive itself to stream it to WSL, which need not have access to the package directory. Process package identity is still checked at launch so unpackaged local dev builds register their own notification identity.

Releases are published from `.github/workflows/release.yml` (`publish=true` on `main`). Every macOS release is signed with the Apple Developer ID Application certificate (`APPLE_CERT_P12`, Hardened Runtime with `assets/macos/entitlements.plist`) and notarized and stapled via Apple's notary service (`APPLE_NOTARY_KEY_P8`), so Gatekeeper accepts it and macOS keeps microphone and Keychain grants across updates. The macOS updater pins Team ID `78AKVJ55P3`. Release notes use the original commit subjects of each merged PR.

## Rejected alternatives

- **One process for the engine and the app.** It saves a few MB, but quitting or updating the app would stop every agent and cut off the phone.
- **Embedding pi through its TypeScript SDK.** It puts a JavaScript runtime in the engine and ties it to pi's internals. RPC is pi's documented interface.
- **Piron's own transcript store.** It would be a second copy of every chat, and it would drift from pi's files.
- **Polling instead of FSEvents and pushed updates.** Polling costs CPU while nothing happens.
- **Grouping projects by git root.** See [Projects](#projects).
