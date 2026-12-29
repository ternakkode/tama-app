# AGENTS.md

This app runs on a user's own computer. It starts the user's installed Claude Code, Codex or Grok and connects it to Tama's server.

| Path | What it is |
|---|---|
| `src/` | The library (`Agent` in `src/agent.rs`) and the commands, `tama-agent` |
| `src/programs/` | How each program is started and read |
| `src/tray/` | The app with an icon and a menu, `tama-tray` |
| `link/` | `tama-agent-link`: the messages and limits that Tama's server shares with the app |
| `package/` | The scripts that make the installers |
| `docs/` | [design](docs/design.md), [messages](docs/protocol.md), [releasing](docs/releasing.md) |

## Rules

- **Read [docs/design.md](docs/design.md) before you change a start setting.** Several look needless and are not.
- **Nothing runs and no file is read on the computer for a bot.** Keep both layers: the start settings in `src/programs/{claude,codex,grok}.rs`, and the check of
  every tool call that ends the program (`Step::Forbidden`).
- **The server is not trusted.** Check what it sends in `src/desk.rs`. Nothing from it may become an option, a path, a program's name, an environment variable or a tool server.
- **Sign-ins stay with the programs.** Never read their sign-in files. Pass every error text through `src/mask.rs` before it is logged or sent.
- **Every program starts through `src/programs/process.rs`**, which ends it with its children. The exceptions are sign-ins: one from the terminal needs that terminal, and one from the
  menu must not take the browser down with it.
- **Keep the text `the session is not open`** and its error `invalid_request`: the server opens the session again when it sees them.
- **The tray holds no rule.** `src/tray/menu.rs` turns the state into rows, `app.rs` acts on a press, and the other files deal with the system.
- **An update is trusted only by its signature**, over the file and the comment with the system and the version. Nothing is unpacked or started before that check in
  `src/tray/update.rs`. The name `Tama-<version>` and the comment are the same in `package/sign-update.sh`.
- **A rule that the server shares lives in `link/`, once.** `link.proto` holds the messages of the connection and
  `computers.proto` those of the other calls. `link/src/lib.rs` holds the types that the code uses. Change a message as [docs/protocol.md](docs/protocol.md#changing-a-message) says.
- **When you change what is sent or kept, change the README with it.** Every sentence there has to be true.
- **Nothing may need GTK or another system library on Linux.**
- **No comments**, in any language or file. A reason that a later reader needs goes into `docs/design.md`.
- **No tests to keep.** To check a change, write a test or a script, run it, and delete it.
- No `unwrap` and no `unsafe`. Keep `Cargo.lock` committed.
- Nothing private in this repository: no key, sign-in, real name, address of a server or path of a computer.

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

The app must also compile for `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`.

To try the app, set `HOME`, `XDG_DATA_HOME` and `TAMA_URL` to scratch values and start it with `dbus-run-session` on Linux: it writes an entry for the login, and holds the lock of your own app.

After a change to a start setting, or before you accept a new version of a program, repeat the checks against a stand-in model: a planted file, a command, `@/path`, `$skill`, a
session without tools, and the first two from a sub-agent. Look at what the program sends to the model, not at what it says.
