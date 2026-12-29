# What the app and Tama's server say to each other

The app talks to one server, `https://usetama.xyz` unless you set `TAMA_URL`. The server never connects to the app: the app opens each connection. `link/` defines every message of the
WebSocket connection below, and both sides compile it.

## Connecting a computer

1. The app makes a random `verifier` (43 characters, base64url of 32 bytes) and a random `state`, starts to listen on a free port of `127.0.0.1`, and opens this page in the user's browser:
   `https://usetama.xyz/connect-computer?name=Studio%20Mac&os=macos&challenge=<challenge>&port=49231&state=<state>`.
   `name` has 1 to 60 characters, `os` is `macos`, `windows` or `linux`, and `challenge` is the base64url SHA-256 of `verifier`, without padding.
2. The user reads there what will happen, is signed in to Tama, and presses Connect. The page goes to
   `http://127.0.0.1:<port>/connected?grant=<grant>&state=<state>`, and to no other address.
3. The app checks `state` and exchanges the grant and its `verifier` for a token of its own.

The approval can only reach the computer whose browser gave it. So a link that someone else sent cannot connect their computer to the user's account. A grant works once, for 5 minutes.

| Request | What it does |
|---|---|
| `POST /v1/computers/claim` | `grant` and `verifier` for `computer_id` and `token`. The grant and the verifier are the proof |
| `GET /v1/computers/self` | With `Authorization: Bearer <token>`: how this computer is listed. The app reads `name` |
| `DELETE /v1/computers/self` | Removes this computer. The token stops at once |
| `GET /v1/computers/link` | The WebSocket connection below. `401` means that the computer was removed |

The token works on the last three only.

The messages of the first three are in [`computers.proto`](../link/proto/tama/link/v1/computers.proto). The app asks for Protobuf (`Accept: application/protobuf, application/json;q=0.5`) and
reads each answer by its `Content-Type`, because an older server answers in JSON. A refusal is a `CallRefused`, or `{ "error": { "code", "message" } }` in JSON.

**The app sends `grant` and `verifier` in Protobuf**, as a `ClaimComputer`. Version 0.4.0 and older send JSON, and the server reads both. A server that reads only JSON refuses the Protobuf
one, and the grant is not used up. The app never sends a grant twice to find out, so release it only after a server that reads both has been live for one release.

## The connection

Every message is one Protobuf message in a binary frame of at most 8 MiB: `FromComputer` from the app and `FromServer` from the server, in
[`link.proto`](../link/proto/tama/link/v1/link.proto). The build makes the Rust types from that file.

### Which language

A number names the language of a connection. Both sides speak two:

| Number | Form |
|---|---|
| 4 | Protobuf in binary frames |
| 3 | The same messages as JSON in text frames, told apart by `type` |

1. The server's answer to the WebSocket request has the header `tama-link-protocols: 4`: the numbers that it speaks in binary frames, with commas between them. A server that
   speaks only JSON sends no such header.
2. The app sends `hello` in Protobuf when 4 is in that list, and in JSON otherwise.
3. The server answers in the form of that `hello`, and the form stays for the whole connection. The server ends it at a frame of the other kind, and the app passes over one.

So an app from before Protobuf still works with a newer server, and the app works with a server from before it. Neither side sends anything twice to find out.

### Values

- **An enum has a value 0, `…_UNSPECIFIED`, that nobody sends.** A 0, an unknown value and a `oneof` without a case make the whole message unreadable. The server then closes the connection, and
  the app leaves the message out.
- **An id, a count or a part that must be there and is not makes the message unreadable too**, so a missing count never counts as 0. A missing text reads as an empty one.
- **The lists in one Protobuf message** (programs, models, sessions, usage) take at most 512 KiB, `LISTS_MAX_BYTES`. An empty item has 2 bytes in the message and about 100 in memory, so 8 MiB of
  them would take hundreds of MB. More is unreadable, and is refused before anything is decoded. The app reports at most a quarter of that as the models of one program, and leaves out the rest.
- A time is a `google.protobuf.Timestamp`. `cost_usd` is a decimal number as text, without an exponent.

### JSON that stays

These hold a document of someone else, and go through as they are:

| Field | Whose it is |
|---|---|
| `mcp_json` of `tool_request` and `tool_reply` | The call and its answer in the Model Context Protocol. The app passes both on unread |
| `arguments_json` of `tool_started`, `tool_arguments` and the voice `call` | What the AI program wrote for the tool |

What the app says to Claude Code, Codex and Grok on this computer is their own language. `connection.json` is read by the app alone, and an older app must be able to read it.

The tables below name the messages and fields of both forms. JSON writes `body` for `mcp_json` and `arguments` for `arguments_json`.

### From the app

| `type` | What it holds |
|---|---|
| `hello` | First message: `protocol`, `app_version` and `programs`. After the first check the list can be empty if no program answered |
| `programs` | `programs` again, at each change. For each program with a known status: `program` (`claude`, `codex`, `grok`), `state` (`not_installed`, `too_old`, `signed_out`, `ready`), `version`, and `models` with `name`, `label`, `description` and `efforts` |
| `voice` | A voice `session` number and an `event` as below |
| `answer` | The answer to a request, with its number `request` |
| `turn_event` | A piece of the reply to the prompt with the number `turn` |
| `turn_ended` | The end of that reply, with its `outcome` |
| `tool_request` | The program calls a tool of Tama: `call`, `program`, `session` and the call itself as `body`. The app passes it on unread |

`answer.kind` is `done`, `opened` (`session`), `joined` (`joined`), `shortened` (`context`), `removed` (`left`: the sessions that still have files here) or `failed` (`outcome`).

`event.kind` is one of these:

| `event.kind` | What it holds |
|---|---|
| `alive` | Nothing: the program still works |
| `text`, `thinking` | `text` |
| `tool_started` | `call_id`, `name`, `owner` (`tama` or `provider`), `arguments` |
| `tool_arguments` | `call_id`, `arguments` that came later |
| `tool_finished` | `call_id`, `name`, `ok` |
| `refused` | `tool` and the first 500 characters of the `request` that the app refused |
| `usage` | For each model `new_input`, `reused_input`, `stored_for_reuse` and `output` tokens. Also `cost_usd`, `context` (`used_tokens`, `size_tokens`), and `shortened` |

`outcome.kind` is `finished`, `cancelled`, `usage_limit` (`resets_at`), `sign_in_expired`, `provider_error` (`error`, `detail`), `could_not_start` (`reason`) or `program_ended`. `error` is
`account`, `model_not_found`, `invalid_request`, `conversation_too_long`, `content_refused`, `unavailable`, `forbidden_tool`, `protocol`, `session_busy` or `other`. `detail` and `reason` are masked and at most 500 characters.

### From the server

| `type` | What it holds |
|---|---|
| `welcome` | The answer to `hello` |
| `refused` | `reason`: `update_app` for a `protocol` that the server does not speak, or `removed`. The app stays off after it |
| `voice` | A voice `session` number and a `command` as below |
| `request` | `request`, `program` and `ask` |
| `tool_reply` | The result of a `tool_request`: `call`, `status`, `body` |

| `ask.kind` | What it holds |
|---|---|
| `open_session` | `resume` (a session's id, or null), `model`, `effort`, `instructions`, and `tools` (`tama` or `none`) |
| `prompt` | `turn`, `session`, `text` |
| `join` | `session` and `text`, for a reply that is being written |
| `cancel`, `shorten`, `close_session` | `session` |
| `remove_sessions` | `sessions`, at most 1,000: the app deletes their files |

No message can name a program's file, a folder, a setting or a tool server on the computer.

One prompt and its reply, written as JSON:

```json
{ "type": "request", "request": 7, "program": "claude",
  "ask": { "kind": "prompt", "turn": 3, "session": "d0ca539d-53be-41d4-ae8f-7c7e9f116a9e", "text": "What moved BTC today?" } }
{ "type": "answer", "request": 7, "answer": { "kind": "done" } }
{ "type": "turn_event", "turn": 3, "event": { "kind": "text", "text": "BTC rose 1.8%" } }
{ "type": "turn_ended", "turn": 3, "outcome": { "kind": "finished" } }
```

### Voice

One temporary Codex session at a time. The server chooses a fresh number for each session. Numbers are local to the connection.

| `command.kind` | What it holds |
|---|---|
| `start` | `sdp`, the browser’s WebRTC offer before it gathers candidates |
| `heartbeat` | Every 3 seconds. After 7 seconds without one the app ends voice |
| `reply` | `call`, `text` (up to 64 KiB) |
| `end` | Stop voice and discard outstanding calls |

| `event.kind` | What it holds |
|---|---|
| `answer` | `sdp`, the WebRTC answer. Each session description is at most 64 KiB |
| `call` | `call` counts from 1. `tool` is `list_bots`, `ask_bot` or `get_bot_reply`. `arguments` is a JSON object encoded as a string of at most 16 KiB |
| `closed` | The session ended or could not start |

No audio or transcript goes over this link. Tool arguments can contain what the speaker asked.

### Limits

- The server pings every 20 seconds. Each side takes 60 seconds of silence as a lost connection, and the app connects again.
- The server answers 16 tool calls at once. A call may take 65 minutes.

## Changing a message

`PROTOCOL` in `link/src/lib.rs` is the number of the Protobuf language, and `JSON_PROTOCOL` that of the JSON one. The server refuses any other number with `update_app`.

- **A new field that may be missing** (`Option` in Rust, `optional` in `link.proto`) keeps the number, when nothing goes wrong if the other side passes over it. Older sides do that in silence.
- **Everything else needs a new number**: a new kind of message or word, a field that must be there, a field that goes or changes its meaning.
- **In `link.proto`, never change the number or the type of a field, and never use a number again.** Write `reserved` for a field that goes.
- **The JSON language does not change any more**, because only released apps and servers speak it. It can go when no installed app uses it: the server logs the number of each connection.

The change goes here first. The server then takes the new commit, and runs before the app with the new number is released. A server that also keeps the number before it refuses nobody. Where
it does not, an app with the old number shows "Update the app" and does not try again until it is started anew, so release right after the server.
