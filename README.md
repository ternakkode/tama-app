# Terbot app

**Bring your own AI.** Use the Claude, ChatGPT or Grok account you already have. Your sign-in stays on your computer, and Terbot adds no charge.

[Terbot](https://aerarie.com) gives you trading bots that you talk to. This app lets your bots run on that account.
It starts Claude Code, Codex or Grok, which you install yourself, and connects it to Terbot. While the app is off, those bots wait.

**It is not released yet.** There is nothing to download, and nobody has tried it on a real Mac or Windows PC. Until then you
can read the code and build it.

Terbot makes this app. Anthropic, OpenAI and SpaceXSI (x.ai) did not make it and do not endorse it. Claude, ChatGPT, Codex and Grok are their names.

## What is sent to Terbot

**When you connect.** The app opens a page of Terbot in your browser, by itself the first time you open the app. The address of that page
holds your computer's name, its system (macOS, Windows or Linux) and codes that work once. So Terbot gets these before you press
Connect. A computer's name often holds your own, such as "Anna's MacBook".

**While you are connected:**

- The app's version. For Claude Code, Codex and Grok each: whether it is installed and signed in, its version, and the models
  that your account offers.
- **All that a bot writes**: its replies, its thinking, and what it asks of its tools, such as the words of a web search. The app passes
  this on as it is.
- How many tokens a reply used, what Claude Code says that it cost, how full the conversation is, and when a used-up limit ends.
- The text of an error, up to 500 characters. The app first hides what looks like an e-mail address, a key or a long code. It
  can miss one, and a folder's name in an error can hold your user name.

Like every website, Terbot also sees your internet address, and it knows when the app is on.

**Claude Code tells the model your account's e-mail address**, and the app cannot switch that off. So a bot on Claude may write it, and what
a bot writes goes to Terbot. Grok tells the model the system and the folder that the app gave it, which holds your user name. Codex tells it
your time zone.

## What is not sent to Terbot

- **Your sign-in.** You sign in on the page of Anthropic, OpenAI or SpaceXSI, with their own program. The app does not open the files in which
  these programs keep it, and no message to Terbot has a place for it.
- **Your files.** The app has no message for them either, and the bots are kept from them as below.
- **Statistics about you.** The app collects none. Claude Code, Codex and Grok send their own to their makers.

Your bots, chats and memory are on Terbot's server, not on your computer. Each conversation goes from there through this app to
Anthropic, OpenAI or SpaceXSI, because their model answers it. Their terms apply to it, and the settings of your account with them say whether they may train their models on it.

## What stays on your computer

The app keeps everything in one folder:

| System | Folder |
|---|---|
| macOS | `~/Library/Application Support/Terbot Agent` |
| Windows | `%LOCALAPPDATA%\Terbot Agent` |
| Linux | `~/.local/share/terbot-agent` |

- `connection.json` holds the key with which this computer connects to Terbot.
- `programs` holds a folder for each of the three programs, apart from your normal settings. Their sign-in is there, and **the text of your bots'
  conversations**, as these programs save it. On a Mac, Claude Code keeps its sign-in in the Keychain.

These files are not encrypted. Other users of the computer cannot read them unless they are administrators, but any program that you start can. When you delete a chat in Terbot,
the app deletes its text here the next time that it is connected. For Codex it can do so only while Codex is installed, and traces can stay in Codex's own database files for a while.

## How bots are kept from your files and commands

A bot reads text that strangers wrote, so a stranger may trick it. That is why a bot gets nothing on your computer:

1. **The app starts each program without its tools for files, commands and web pages.** What is left are Terbot's tools, which work on Terbot's
   server, the web search that Anthropic, OpenAI or SpaceXSI runs itself, aids that touch nothing, such as a to-do list, and helpers of the bot with the same limits.
2. **The app reads every tool call.** It refuses each request for a permission, except to start such a helper, and ends the program at the first tool that is not allowed.
3. **Terbot's server cannot ask for more.** Its messages hold a model, a conversation and text. None can name a program, a file, a
   folder or a setting. [All messages](docs/protocol.md) are listed.

The limits of this:

- It is not a wall of the operating system. Claude Code, Codex and Grok run with your rights. We rely on their settings, which we tried
  with Claude Code 2.1.358, Codex 0.179.0 and Grok 1.0.116 on Linux and with a stand-in for Windows, not on a real Mac or PC. A fault in them, or a new tool in a later version, can get past the first step. The second
  sees a call when the program tells of it, which can be when it starts to run.
- Whoever controls Terbot's server can have your account answer while the app is on, and that counts against your plan.
- Your bots use your account also when you are away: for schedules, titles and memory.

[docs/design.md](docs/design.md) has the details, and what we have not checked.

## Build it

You need [Rust](https://rustup.rs) and a C compiler: Xcode's command line tools on a Mac, Visual Studio's C++ build tools on Windows, `build-essential` on Debian and Ubuntu.

```sh
cargo build --release --locked
```

This makes two programs in `target/release`: `terbot-tray`, the app with an icon and a menu, and `terbot-agent`, the same as commands for a terminal.
What you build yourself never updates itself. The app needs one of the three programs, and a Terbot account.

## Check a download

This is for later, when there are releases. Each release will come from [one public script](.github/workflows/packages.yml) on GitHub's computers. With
[GitHub's command line](https://cli.github.com), this tells you whether a file was built there, and from which version of this code:

```sh
gh attestation verify <file> --repo ternakkode/terbot-app --signer-workflow ternakkode/terbot-app/.github/workflows/packages.yml
```

- It does not say that the code is good, nor who changed it. Read the code of that version for that.
- On macOS and Windows an installed app takes an update only when it is signed with a key that is on our own computer, not on GitHub and not on Terbot's server. The
  update files carry this signature (`macos.minisig`, `windows.minisig`), and you can check it with [minisign](https://jedisct1.github.io/minisign/).
- The app looks for updates here on GitHub every hour. So GitHub sees your internet address too.

## Remove it

1. In the app's menu, choose "Disconnect this computer". Terbot then forgets this computer and its key stops working.
2. In the same menu, take the tick from "Start when I log in", then choose Quit.
3. Delete the app. On Windows, uninstall Terbot in Settings, and say yes when it asks about the connection and the sign-ins. On Debian and Ubuntu, run `sudo apt remove terbot`.
4. Delete the folder from the table above. This removes the sign-ins and the text of conversations. Disconnecting alone does not.

To be sure that a sign-in is over, for example of a computer that you lost, also end it in your account at Anthropic, OpenAI or SpaceXSI.

## Report a problem

For something that can harm users, see [SECURITY.md](SECURITY.md). For anything else, open an issue. Never put a key, a sign-in or a chat in it.

## Licence

[Apache License 2.0](LICENSE).
