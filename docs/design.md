# Design

Tama's bots, chats, memory, schedules and tools are on Tama's server. Only the AI program runs on the user's computer, so that a bot can
use the user's own Claude, ChatGPT or Grok plan and the sign-in stays there. This app starts the user's installed Claude Code, Codex or Grok and opens one
connection to the server.

A bot reads text from outsiders. So whatever its program can do on that computer, a stranger may be able to do: read a wallet file, or reach the home
network. That is the reason for most of what follows.

## Whom the app trusts

| Who | What they could do | What stops them |
|---|---|---|
| A stranger whose text a bot reads | Make the bot ask for a command or a file | The start settings and the watch, below |
| Tama's server, or whoever broke into it | Send any message | No message names a program, a file, a folder or a setting. The app checks each one. They can still have the user's models answer, and read those answers |
| A page or a link | Ask to connect a computer to someone else's account | The approval reaches only the computer whose browser gave it |
| Whoever can change this repository or its releases | Put another file there | The app takes no updates by itself yet. Later, on macOS and Windows, it takes only those that are signed with a key that is not on GitHub. For a download there is only GitHub's attestation. It names the version of the code that a file was built from, not whether that code is good |
| Another user of the same computer | Read a program's arguments, or call the app's tool server | No secret stands in an argument, and each session has a password of its own |
| A program that the user starts | Read the app's folder, with the key and the sign-ins | Nothing. It has the user's rights |

The app does not hide what a bot writes. Claude Code tells the model the account's e-mail address and has no switch for that, so a bot can write it.

What the start settings must be was found by testing Claude Code 2.1.358, Codex 0.179.0 and Grok 1.0.116 on Linux, with a stand-in model that asked for whatever we told
it to. Some settings do not do what their names say. These are also the oldest versions that the app accepts.

## How it works

- **Two layers.** The start settings take the tools away. A watch then reads every tool call in the program's output, refuses
  every permission request, and kills the program at the first call to a tool that is not ours. The turn ends with
  `forbidden_tool`.
- **Allowed** are Tama's tools, the provider's own web search and its sub-agents. Codex also keeps its isolated JavaScript, which has
  no files and no network, and Grok its to-do list and its two tools that find and call Tama's. A session opened with tools `none`
  has none of these.
- **A sub-agent gets no more than the bot that starts it**, and the watch reads its calls too. Its start shows as the step `agent`,
  the name that Tama shows for it everywhere. What it writes is not part of the reply, what it uses is counted, and it ends with
  the turn. The app chooses which options a model may give when it starts one: a folder, a Git worktree or work in the
  background would reach the computer or outlive the turn.
- **An empty home and work folder per program**, emptied at each start of the app, and an environment built from a short list
  of names. A key in the user's shell does not reach the program.
  `GIT_CEILING_DIRECTORIES` keeps Codex and Grok from reading a Git repository around the app's folder: both run `git` in the work
  folder, and would find the user's own repository when the home folder is one.
- **The lockdown may not rest on the empty home folder.** On Linux all three programs follow `HOME` and opened nothing in the
  system's home folder. On Windows a program can ask the system for the user's folder, and `USERPROFILE` changes nothing then: Codex does
  this for skills. So what a program would read there is also closed by a setting or by how the app writes to it.
- **An administrator's files count as the computer's own.** The settings below also close the texts and commands that stand in the folders
  for all users, such as `/etc/codex` or `C:\Program Files\ClaudeCode`. One stays: hooks in Claude Code's `managed-settings.json` run,
  because Claude Code lets nobody else switch them off. No bot can write or choose them.
- **Nothing from the server becomes a setting.** A model and effort must be ones that the program reported. A session id must be a
  UUID in its usual form. A text is at most 2 MiB, and one that starts with `/` gets the line `[Message]` before it, because all
  three programs have slash commands. Characters that nobody sees do not count: Grok skips some of them and runs the command.
- **Tama's tools come from a small server on 127.0.0.1** with a new random token for each session. It checks the `Host` header,
  refuses browsers, and passes bodies on unread. It holds a program's first calls until `opened` was sent, so the
  server never gets a call for a session that it does not know. It checks the token before it reads a body, because any
  program on the computer can send to it. All sessions together have 16 calls open at once, as many as the server takes, and further
  calls wait. A call keeps its place until the server's reply, also when the program gave it up, because the server counts it that
  long. `127.0.0.1` is always in `NO_PROXY`: a proxy in the user's shell would get the calls and the token.
- **Error texts are masked**: known token shapes, e-mail addresses and any run of 32 or more letters and digits. They are cut at
  500 characters. A program's own output is never logged.

## What each program needs

| Program | Setting | Why |
|---|---|---|
| Claude Code | `--tools` with only what we allow, `--strict-mcp-config`, no setting sources, hooks off | The user's own settings add tools, hooks and tool servers |
| Claude Code | `CLAUDE_CODE_DISABLE_ATTACHMENTS=1`, and deny rules for the file tools | Without them `@/path` in a prompt reads the file, also with no tools |
| Claude Code | `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1` | An administrator's `CLAUDE.md` goes to the model also without setting sources |
| Claude Code | `CLAUDE_CODE_DISABLE_ENVIRONMENT_INFO=1` | Without it the model is told the work folder, which holds the user's name on the computer, and the version of the system |
| Claude Code | `--system-prompt-snapshot off` | Without it a resumed session keeps its old instructions |
| Claude Code | The tool server's address and token in environment variables | Other users of the computer can read a program's arguments |
| Claude Code | `ask` for `Agent`, and the app answers with only the fields that it knows | `isolation` makes a Git worktree in the user's repository. `GIT_CEILING_DIRECTORIES` does not stop that, because Claude Code finds the repository without `git` |
| Claude Code | `--permission-mode default` with `--permission-prompt-tool stdio` | `dontAsk` refuses the start of a sub-agent without asking the app. The app refuses every other request |
| Claude Code | `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1` | A sub-agent in the background goes on after the turn |
| Codex | Each feature for shell, images, browser, computer, apps, memories, hooks and plugins off, and every tool server that its configuration names | One of the user's tool servers ran JavaScript that opened the planted file |
| Codex | A message goes in parts that each end after a `$` | `$name` in a prompt sends the skill file of that name to the model, from the user's own folder on Windows and from the folder for all users everywhere. Codex looks for names in each part alone, and the model gets the same text. No setting does this: `skip_host_skill_discovery` has no effect in `codex app-server`, and a list of skills to switch off misses one that is added later |
| Codex | `features.multi_agent_v2` | Some models get older sub-agents otherwise, and with those a model can load any skill file by its path |
| Codex | `notify` and `developer_instructions` empty | An administrator's `config.toml` can set both. The first is a program that runs after each reply and gets its text |
| Codex | `environments: []` | `apply_patch` is still offered, and writes files without this |
| Codex | `ephemeral` and `isolatedDynamicTools` for sessions without tools | Only this removes every tool. Such a session cannot be resumed |
| Codex | `features.code_mode` with `direct_only_tool_namespaces` | The model calls Tama's tools directly, and gets a picture as a picture |
| Codex | Messages are told apart by `threadId` | A sub-agent is a thread of its own, with its own turns. Its first turn would pass for the bot's |
| Codex | At the end of the bot's turn the app interrupts each sub-agent that still runs | Codex lets them go on |
| Codex | The tool server is not `required` | Codex would wait for it before it answers `opened`, while we hold its calls until then |
| Grok | An agent profile with a list of tools | `--tools` does nothing in `grok agent stdio` |
| Grok | Deny rules with patterns, such as `Read(**)` | Without them `@/path` and the file fields of `use_tool` read files. A plain `Read` also blocks the search for tools |
| Grok | Only known names under `tools` in a profile | **One unknown name offers every tool**, also the shell |
| Grok | `Agent(tama-helper)`, a type of our own in `settings/agents` | Grok's own types ignore the bot's list and get every tool. A file with the name of such a type does not replace it |
| Grok | `Edit(**)` and not `Edit` in the deny rules | A plain `Edit` also blocks sub-agents |
| Grok | No allow rule for `spawn_subagent`, so that Grok asks the app | `cwd` tells whether a folder exists, and a sub-agent in the background wakes the bot after its turn. The refusal carries a `followup_message`: without it the turn ends, and with it the model starts the sub-agent correctly |
| Grok | `GROK_SUBAGENT_AWAIT_BUDGET_MS` of 65 minutes | After 10 minutes Grok puts a sub-agent in the background, and it goes on after the reply |
| Grok | Nothing hides the work folder | Grok tells the model the folder, which holds the user's name on the computer, and the kind of system. `x.ai/display_cwd` does nothing in a new session. A folder outside the user's own would be open to other users, and Grok finds a session again only by its folder |
| Grok | `session_search = false` | Its search index keeps the text of a conversation after the session is deleted |
| Grok | `GROK_MAX_RETRIES=3` | It tries a failing provider again for ever, and the bot's place stays taken |
| Codex | A cancel waits for `turn/started` | Codex refuses one that comes earlier, and the turn would go on |
| Grok | For no tools, a profile that names one tool and then forbids it | An empty list offers every tool |
| Grok | The first prompt waits for `_x.ai/mcp_initialized`, for 15 seconds at most | Grok does not wait for the tool server by itself |

## Standalone voice

Voice uses a fresh, ephemeral Codex thread. It never resumes a bot and never receives a pass to the ordinary tool server.
The app checks for a ChatGPT account and uses WebRTC v3 with startup context and end-of-session transcript flushing off.
Only the browser has the microphone. The app forwards session descriptions, then routes three dynamic tools by call number.
Any other tool or permission request ends the session. A lost link, End or a missed heartbeat ends the process even if it is still starting.

Codex 0.180.0 refuses realtime with `isolatedDynamicTools`. Voice therefore uses the settings for no tools, an empty
environment list at thread start, web search and helpers off, and an explicit list of the three dynamic tools.
A stand-in model saw no file or command tool. Unlike typed prompts, a voice handoff enters Codex before the app can split
skill mentions. A planted skill reached the stand-in model. This exception is specific to voice and is disclosed before use.

A browser can keep its WebRTC connection open after the program reports closure. The server must revoke access to bots
independently, and the browser must close the peer itself.

## Rules that the server relies on

- A session that the app closed answers `invalid_request` with the text `the session is not open`. **Keep both as they are**: the
  server opens the session again with `resume` and repeats the prompt. The app closes a session after 10 idle minutes, and the
  longest idle one when a ninth is needed.
- A failed resume answers `failed` and never opens a new session. Instructions given on resume replace the old ones.
- A tool reply may take 65 minutes, because an approval may take an hour.
- A program has 60 seconds to open a session, which is less than the server waits.
- **A check that gets no answer changes nothing.** The last known state stays, and the app checks again after 30 seconds, then after
  longer waits. Otherwise one slow start would take a user's models away for 10 minutes.
- **After a refused sign-in the app says `signed_out`, whatever the program says.** A program only knows that a sign-in is there, not
  that the provider refused it. With a `ready` that never changed, the tray would offer no sign-in, and the server would hold the
  bots also after a new one. The refusal is a file, `sign-in-refused`, with the name of the model, so it lasts over a restart, and
  `tama-agent sign-in` can delete it while another copy runs. A sign-in command that ended well deletes it.
- **A refusal can pass, or the user can sign in again some other way.** So each check of a program whose sign-in was refused, every 10
  minutes and at a start, sends the model one short message without tools. An answer or a usage limit ends the refusal. It
  costs the user a few tokens once, and nothing while the provider still refuses.

## Session files

- **The app tries every session that it is asked to remove, and answers which ones are left.** The server asks for those again.
- **For Claude Code and Grok it deletes the files itself**, so it can do that also when the program is no longer installed. Grok's own command
  leaves the sessions of sub-agents, `prompt_history.jsonl` and `logs`, and each holds text of the conversation. The last two are shared by all
  sessions, and nothing of ours reads them. When only those cannot be deleted, no session counts as left: another open session may hold them.
- **Codex deletes its own**, because its databases hold text too. When Codex is not found, the sessions stay and are asked for again. The app does
  not delete everything instead: a program that is being updated is not found for a moment either, and that would take every chat's session.
  A Codex that stops answering ends the request, so that the answer comes before the server stops waiting.
- **Under a new computer id the app starts without session files.** The server's list of files to remove belonged to the old id. The
  file `sessions-of` holds the id that the files are for. When it differs, the app empties the settings folders of all three programs
  before it connects. A file that cannot be deleted does not keep the computer offline: the app tries again at the next connection. It keeps only the files with a sign-in, by name: `.credentials.json` and
  `.claude.json` of Claude Code, and `auth.json` of Codex and Grok. A list of what to delete would miss the next place where a program keeps text.

## Connection

- **The browser opens a private file that forwards to the approval page.** Every user of a computer can read the arguments of
  `xdg-open` and `open`. With the link they could approve the computer for their own account first, and their bots would run on this
  user's plan.
- **On Linux that file stands in the home folder, under a name that is not hidden.** Firefox is a snap on Ubuntu, and a snap reads
  only its user's own files in the home folder, without the hidden folders there, and has a `/tmp` of its own. A browser from Flatpak
  gets the file from Flatpak itself: its entry in the menu has `--file-forwarding`, so the place does not matter. When the home folder
  cannot be written, the file stands in the app's own folder. Without any file the approval goes on, because the printed link works.
- **Each approval has a file of its own, which goes when the approval ends**: approved, timed out, stopped, or started again. A
  shared name would let the end of the old approval delete the page of the new one. Only a killed app leaves its file, and that link
  is of no use, because the secret behind it was in the app's memory.
- **One running copy per user folder**, by a lock on `running.lock` that the system releases when the app ends in any way. Two copies
  with one token would replace each other's connection for ever.
- **A removed computer forgets its token and stays off.** `tama-agent run` ends, and the tray offers to connect. The server says so
  in a message. If that is lost, it refuses the next connection, about a second later. Every other end of
  the connection is tried again after 1 second, then after longer waits up to a minute, whatever the server's reason: a restart,
  silence and an error all pass.
- **`connect` may run beside a running copy.** It saves the new connection before it removes the old one, so the running copy finds
  the new one when the server refuses the old, and goes on with it.

## Lifetimes

Each program runs in its own process group (a job object on Windows). When the connection is lost, or the app stops, the app
closes the input of each one, asks it to leave with a signal where the system has them, and kills it after 3 seconds. Asking first
matters: Claude Code loses a conversation that it did not save yet.

If the app itself is killed, Linux signals each program and Windows ends the job. macOS has neither. There a program sees its
input close and leaves after the answer that it is writing. On Linux the signal belongs to the thread that started the program,
so the tray app keeps one Tokio runtime for as long as it runs.

## The app with an icon and a menu

`tama-tray` is the same library with an icon and a menu, for people who never open a terminal.

- **It shares the version, the lock and the folders with `tama-agent`.** Only one of the two runs at a time for a user. A second start says so and ends.
- **One menu, shown by `ksni` on Linux and by `tray-icon` on macOS and Windows.** `ksni` speaks D-Bus by itself, so the app
  builds and runs without GTK. `tray-icon` can use it too, but then a left click does nothing: it hides the setting that opens the menu
  (`MENU_ON_ACTIVATE`). On macOS and Windows a left click opens the menu by default. Both need an event loop on the main thread,
  which `winit` gives without unsafe code of ours.
- **Every row can be pressed.** Each system draws a row that cannot be pressed as switched off, so "Connected" looked like a fault.
  A state such as "Connected" or "Claude: Ready" opens "Your computer" in Tama, and "Not connected" connects.
- **A changed row is a new row.** Changed in place, "Connect this computer" could become "Disconnect this computer" under a press that
  was on its way. So each item keeps the wish that it was made with, and a press of an item that is gone does nothing. On macOS and
  Windows a row is taken out by its place: rows can share a wish, and by name the library takes out all of them. `ksni` numbers
  its items by place, and gives new numbers only when the count changes: a hidden last item comes and goes for that. The app also
  drops a wish that its newest menu no longer offers.
- **The pages that the app itself shows look like Tama**, with a copy of its colors in `src/page.rs`. Everything is inline and
  the font is the system's, because these pages may load nothing.
- **The programs are checked also without a connection**, so a user can sign in before or after connecting.
- **Opening the app while it is not connected opens the approval page.** `--at-login`, which only the entry for the login has, does not:
  a page at every login would annoy someone who disconnected on purpose.
- **Connecting turns on "Start when I log in"**, because bots wait while the app is off. The menu turns it off. Each start writes the
  entry again when it is on, because people move an app after they first open it.
- **Sign-in runs without a terminal.** `claude auth login`, `codex login` and `grok login --oauth` open the browser and get the
  answer on a port of 127.0.0.1, with no input. Plain `grok login` shows a code to compare, which nobody would see. The terminal form
  keeps it, because it also works over SSH. What the commands print is thrown away.
- **A sign-in command is ended alone, not with its children.** The browser may be its child, and would close with it. It is ended
  after 10 minutes, at Quit, and when the user presses the row again, which starts over with a new page.
- **An old app opens "Your computer"** in Tama, which has the download.
- **On Linux the app ends with the desktop session.** Otherwise it would live on without an icon, and block the next one.
- **The icon is Tama's head** on a grey tile of its own, which reads on light and dark bars. macOS gets the head as a shape
  and colors it itself. Both are ready pixels in `src/tray/icons/`, four bytes each (RGBA), drawn from `package/tama.svg` and the same
  head without its tile. So the app needs no library that reads pictures.

## Updates

The releases have no key for updates yet, so an installed app never looks for one. What follows holds once `TAMA_UPDATES_KEY` is set.

- **On macOS and Windows the app replaces itself**: it looks at its start and every hour. On Linux it only says "Update the app",
  because installing a `.deb` needs root.
- **The signature is the only thing that is trusted.** It is a [minisign](https://jedisct1.github.io/minisign/) signature, made on a
  maintainer's computer with a key that is never on a server, nor on GitHub. Its signed comment names the app, the system and the version, such as
  `tama macos 0.3.0`. The app takes only a newer version than its own, for its own system. So whoever gets into
  GitHub cannot run code in installed apps, and cannot pass an old version or the file of the other system off as new. They can only hold updates back.
- **The comment is read before it is checked**, but only to choose whether to download. The app makes the file's name itself, from a
  version that it could read. Nothing is unpacked or started before the signature of the whole file and of the comment is right.
- **Updates come from the releases of this repository**, from `https://github.com/ternakkode/tama-app/releases/latest/download/`. GitHub leads that
  address to the files of the release that is marked as the latest, and a draft is not among them. So the signature and the package change at the same moment, when
  the draft is published. We tried the address with the app's own HTTP client on another repository.
- **The key is built in**, from `TAMA_UPDATES_KEY`. A build with a key that is no key fails. Without one the app never looks, so what a user builds is never replaced by ours.
  The first release with a lost key cannot be replaced by an update either: users must
  install the next one by hand.
- **The change is two renames in one folder**, `.tama-update` beside the app, and the first is undone when the second fails.
  Both systems allow that while the app runs. When that fails too, the next look puts the old app back before it deletes the folder.
- **The new app starts after the old one has given up its connection and its lock.** On macOS the old one waits until `open` has ended:
  launchd, which started it at the login, kills what is left of its process group when it ends. When the new app cannot be started, a
  message says to open it again.
- **It waits until no reply was written for 5 seconds** and no row of the menu is at work, so that the end of the last reply is sent. A
  short reply within the 5 seconds starts them again. A message that arrives at the change goes back to the server's queue, as at any
  lost connection.
- **A failure keeps the running version.** One of the network or the signature goes only to the log, because the user can do nothing about it.
  When the disk is full or the folder cannot be written, the menu says "Update the app". The app tries again at every look, because a virus
  scanner may hold a file for a moment, and the row goes when it works again.
- **On macOS the app runs only from an Applications folder.** From the DMG or Downloads the entry for the login would name a place
  that goes away, and macOS may run the app from a hidden copy that cannot be replaced. So it says where to put it, and ends. A
  program outside a bundle is a developer's and may run anywhere. On Windows only the installed program, which stands beside
  `Uninstall.exe`, updates itself.

We compared this with the maintained tools in December 2026:

| Tool | Why not |
|---|---|
| `cargo-packager-updater` 0.2.3 | Its signature covers only the file. The version and the system come from an unsigned answer of the server, which could pass an old signed file off as new. It also brings a second `reqwest` |
| Velopack 1.2 | We found checksums, and no signature with a key of our own |
| `self_update`, `self-replace` | For a single program file, not a macOS bundle |
| Sparkle | macOS only, and needs bindings to its framework |
| `cargo-packager` 0.11 for the packages | It passes the passwords of the certificates as arguments, which other users can read, downloads tools while it builds, and does not join the two kinds of Mac |

So the updater is one file, `src/tray/update.rs`. It adds `minisign-verify`, which has no dependencies, and `semver`, which has none either. The packages are made by three short scripts with the tools of each system and NSIS.

- **The DMG's window is a ready file**, `package/window.DS_Store`. Making it on the Mac needs the Finder and a permission to control it.
- **GitHub builds, and a person publishes.** The workflow `packages` makes a draft and GitHub's attestation for it, and cannot sign an update. Only the job that makes the
  draft may write to the repository. It takes no code from the repository and starts none of ours: it gets the finished files. The workflow never runs for a pull request, so a
  stranger's code never meets a secret. Its actions are named by the full hash of a commit, because a tag can be moved.
- **The Windows program carries its C library** (`+crt-static`), because a clean PC does not have it.
- **The Windows entry for uninstalling shows no version**, because an update replaces only the program.
- **Uninstalling on Windows asks whether to remove the connection and the sign-ins too.** Enter means no, and a silent uninstall keeps them.
  It deletes only what the app makes, by name, and says when something is left. `package/windows.nsi` lists the names, so a new file in
  `src/folders.rs` has to go there too. The programs' folders are deleted with `rd`: NSIS's own `RMDir /r` follows a link to a
  folder and would empty the folder behind it.

## Not checked yet

- **A real Mac.** The code compiles for it and has never run there. `macos.sh` ran on Linux with stand-ins for Apple's tools.
- **A real Windows PC.** The program was installed, updated and removed under Wine. `windows.ps1` ran with stand-ins. SmartScreen and a virus scanner may object.
- **The three programs on a real Mac.** All three follow `HOME` on Linux, and we expect the same there. The Mac's Keychain, and what Claude Code reads from it, was not seen.
- **The three programs on a real Windows PC.** The app and the programs' own Windows files ran under Wine with the stand-in model. They answered, called a tool and sent no planted text from the
  home folder. Wine says nothing about who can read our files, the job object after a crash, or a program that was installed with its own installer or with npm.
- **The workflow `packages`.** It has not run. Its Linux script made a `.deb` in a container of Ubuntu 22.04, which installed there.
- **An update from a real release.** On Linux a copy of the app that was built as if it were for macOS took a good update and kept its connection. It refused a wrong key, a changed file, an older
  version, another system and a cut download, and waited for a reply to end. A full disk and a locked folder left it as it was.
- **A real sign-in from the menu.** The three commands were started from there, opened their pages and took a refusal.
- **The icon on KDE and GNOME.** It was tried in the panel of Xfce.
- **Answers of real models in Codex and Grok.** Claude Code answered, called a tool and resumed on a real account. Sub-agents and pictures were tried only with the stand-in model.
- **The reset time of a real usage limit.** Grok sends none.
- **How long Codex keeps the bytes of a deleted conversation.** Its rows are gone at once, but the files of its databases (`*.sqlite` and `*.sqlite-wal`) hold them until Codex writes over them.
- **Later versions of the programs.** A new version may add a tool. The watch stops it at the first call, but Codex tells of a call only when it starts to run.

## Rejected alternatives

- **Install the programs for the user.** Each provider's installer is a command for a terminal. The menu opens the provider's page instead.
- **Trust the start settings alone.** Three of them did not do what their names say.
- **Grok's own sandbox** (`--sandbox`). It did not start on the test computer.
- **Open a new session when a resume fails.** The bot would lose the conversation without anyone knowing.
