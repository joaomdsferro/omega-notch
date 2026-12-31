# Omega Notch IPC protocol

Newline-delimited JSON over a Unix domain socket:

```
$XDG_RUNTIME_DIR/omega-notch.sock                                  (Linux)
~/Library/Application Support/omega-notch/omega-notch.sock          (macOS)
```

Only its owner can connect: the socket is `0600`, in a folder only its owner
can open.

Protocol version: **6**

New messages and new fields are optional, and clients ignore what they do
not know, so adding them leaves the version as it is. It goes up only when a
message or field is removed or changes meaning. The `(vN)` tags below mark
when something arrived before this rule.

The socket path can be overridden with `OMEGA_NOTCH_SOCKET`.

## Client → Engine

| type | fields | purpose |
|---|---|---|
| `hello` | `client`, `version` | identify shell |
| `subscribe` | — | receive push events + immediate snapshot |
| `get_snapshot` | — | one-shot snapshot |
| `refresh` | `provider?` | force provider refresh |
| `get_config` | — | current config |
| `set_config` | `config` | replace config (persisted) |
| `open_chat` | `provider`, `id`, `cwd?`, `title?`, `surface?` | raise the chat's window, or resume it in a new one |
| `get_dashboard` | `days?` (7–90, default 30), `search?`, `project?`, `session?` | persisted history + cost estimates |
| `analyze_usage` | `model` (`sonnet`/`opus`), `request?`, `days?`, `search?`, `project?`, `session?` | ask Claude for advice on that dashboard's sessions |
| `window_focused` | `pid`, `title?` | the window now in front (macOS); a finished chat it shows is read |
| `mark_read` | `chats` (`[{provider, id}]`, at most 500 heeded) | mark these chats read without opening them ("Mark all read"); only chats the engine lists as unread are heeded |
| `answer_permission` | `id`, `allow`, `always?` | answer a request from `permissions_updated`; one already settled is ignored |
| `set_answer_permissions` | `enabled` | add the permission hook to Claude Code's settings, or take it out |
| `copilot_sign_in` | — | start GitHub's device flow; progress comes back as `copilot_login` |
| `grok_sign_in` | — | start x.ai's device flow; progress comes back as `grok_login` |
| `ping` | — | liveness |

## Engine → Client

| type | fields |
|---|---|
| `hello` | `server`, `version`, `protocol` |
| `snapshot` | `providers`, `readings`, `sessions`, `chats`, `tokens`, `config` |
| `activity_updated` | `chats`, `tokens` |
| `usage_updated` | `reading` |
| `dashboard` | `points`, `costs`, `total_usd`, `models`, `sessions`, `search?`, `project?`, `session?`, `projects`, `suggestions` |
| `session_updated` | `session` |
| `session_finished` | `session` |
| `session_waiting` | `session` |
| `forecasts_updated` | `forecasts` |
| `limit_ahead` | `forecast` |
| `permissions_updated` | `enabled`, `requests`, `error?` |
| `limit_reached`, `limit_back` | `limit` |
| `config_updated` | `config` |
| `raise_window` | `pids`, `hints`, `tty?` |
| `usage_analysis` | `state`, `model`, `text`, `request` |
| `copilot_login`, `grok_login` | `login` |
| `pong` | — |
| `error` | `message` |

`raise_window` (v4) answers `open_chat` on macOS when the chat runs in a
live session: the engine has brought the app forward, and the client picks the
window. `pids` is the session's process and its parents, nearest first; the
first one that is an app owns the window. `hints` are words its title may
carry, best first. `tty` is the session's terminal (`/dev/ttys003`), for
picking the tab. Other clients ignore it.

`copilot_login` and `grok_login` report a sign-in started from a shell. `login`
has a `state`: `pending`, with the `user_code` to confirm, the
`verification_uri` to open and `expires_at`; then `signed_in`, or `failed` with
a `message`. For Grok, `verification_uri` has the code filled in already when
x.ai offers such a page. The tokens stay in the engine and are never sent. A
second request while a sign-in is pending is ignored.

`forecasts_updated` (v6) lists every limit that, at its pace over the last 45
minutes, runs out before it resets: `provider`, `display_name`, `label` (the
window's name), `runs_out_at` and `resets_at`. It is an estimate, made only
from enough fresh readings and at most 5 hours ahead. It follows each
snapshot asked for and is sent again on every change. `limit_ahead`
carries one of them, once per window, when at least half is used and it runs
out within the hour; `alerts.limits` and muted providers silence it. Older clients ignore
both.

`permissions_updated` (v6) lists every Claude Code permission request waiting
for an answer, oldest first. It follows each snapshot asked for and is sent again on every change. Each has `id`, `provider`, `session_id`,
`project?`, `tool`, `description?`, `detail` (plain text: the command, the edit
or the tool's input, with hidden characters spelled out), `whole` and
`requested_at`. When `whole` is false `detail` was cut, and the engine takes a
denial but not an approval. `always?` says in words which rule Claude Code offers
to keep for it; answering with `always` allows it and keeps that rule. A request leaves the list when it is answered here
or in the terminal. `enabled` says whether the hook is in Claude Code's
settings; `error` says why changing that failed. Older clients ignore it.

`limit_reached` (v5) says a provider's headline window (its first) has passed
80% or reached 100%: `limit` has `provider`, `display_name`, `label` (the
window's name), `used_pct`, `threshold` (80 or 100) and `resets_at?`. Each
threshold is sent once, and again only after usage falls 10 points below it
(a new window); the engine's first reading of a provider sets the starting
point without one. Muted providers, and `alerts.limits` off, send none. Older
clients ignore it.

`limit_back` (v6) says a limit that had run out has room again, once every
window of that provider is under 90%. `limit` has the same fields: `label` is
the window that ran out, `used_pct` the tightest one now. The same settings
silence it, and older clients ignore it.

`config.alerts.paused_until`, when present, is the time until which shells
announce nothing: no sound, no notification, no notch opening by itself. The
engine keeps sending every message, and a time in the past means not paused.

`snapshot` carries `providers`: every provider the engine can fetch, in
display order, each `{ "id": "claude_code", "display_name": "Claude Code",
"detected": true }`. Shells build their provider lists from it instead of
hardcoding ids, and a newer engine can add one without an older shell failing
to read it. `detected` (additive) says the tool left something on this
machine (its folder, sign-in or binary), so a shell can put those first; an
engine without it is read as having found every provider.

Provider ids are open strings (`provider_id`); the engine's registry decides
which ones it can fetch, and an unknown id reads as disabled rather than an
error. `config.providers` is the same open map (`{ "<id>": true }`), a
missing id meaning on; `config.alerts.muted` is the same map for muted limit
alerts, a missing id meaning not muted.

The engine names every provider of its registry in `config.providers` when it
starts: one the file does not name yet starts on only if it is detected. The
ones left off that way are listed in `config.undetected`, and the engine turns
each on, and drops it from the list, once it is detected. Switching one on by
hand also drops it, so switching it off again stays off. Shells should write
`undetected` back unchanged.

`session_updated` carries a provider's overall state (waiting outranks busy,
busy outranks idle). `session_finished` and `session_waiting` are about one
session and are there to be announced; they do not replace that state.

## Chats and tokens

```json
{
  "provider": "claude_code", "id": "…", "title": "Sidebar resize performance",
  "project": "omega-zap", "cwd": "/home/me/omega-zap", "model": "Opus 5.5",
  "surface": "VS Code", "state": "busy", "live": true,
  "updated_at": "2026-09-30T14:42:26Z", "messages": 12,
  "tokens": { "input": 412, "output": 28247, "cache_read": 3357968, "cache_write": 128178 },
  "context_tokens": 151320
}
```

Optional per provider: `tokens`, `context_tokens`, `context_pct`,
`lines_added`, `lines_removed`, and `preview` (v6, additive): the opening
words of the chat's latest message, one line, when the provider keeps a
local log (Grok Bot's bots). Chats arrive newest first, at most 8 per
provider.

`avatar_shape` and `avatar_color` (v6, additive) carry the bot avatar Grok
Bot's roster names: `blob`, `cloud`, `teardrop`… in `orange`, `blue`,
`violet`… The shell draws the shape in the colour; bots and groups the
roster has not styled carry neither. Older clients ignore the fields.

`unread` (v6) is true for a chat that stopped with a reply newer than both
your latest prompt in it and the last time you looked at it. Looking means
`open_chat` on it that succeeds, `mark_read` naming it, or (macOS) `window_focused` naming the app that runs it:
the engine picks the live session under `pid` whose chat title, name or
folder the window's `title` carries best, or the only one when there is no
title. Sessions the title fits equally well (VS Code captions a chat's tab
with the folder alone) go to the only one of them that is unread. Anything
less clear marks nothing. Only Claude Code says when it last replied,
so other tools' chats are never unread. The marks are kept in `seen.json`
(mode 600) next to `history.db`; on the first run every chat already on disk
counts as read. Older clients ignore the field.

```json
{
  "provider": "claude_code",
  "today": { "input": 0, "output": 0, "cache_read": 0, "cache_write": 0 },
  "week":  { "input": 0, "output": 0, "cache_read": 0, "cache_write": 0 },
  "daily": [{ "date": "2026-09-24", "total": 0, "fresh": 0 }],
  "models_today": [{ "model": "Opus 5.5", "total": 0, "fresh": 0 }]
}
```

`daily` is the last seven local days, oldest first. A streamed message is
counted once, at its final size. `fresh` is `total` without cache re-reads,
the count the card shows; an engine from before 0.0.9 does not send it.

## Dashboard history

Persisted by the engine in `~/.local/share/omega-notch/history.db`
(`~/Library/Application Support/omega-notch/history.db` on macOS). Every
activity refresh rewrites the days it covers (the last seven), and on first
start the engine backfills every older Claude Code day still on disk.
`daily_tokens` holds one row per tool and day (`points`):

```json
{
  "provider": "claude_code", "date": "2026-10-01",
  "input": 412, "output": 28247, "cache_read": 3357968,
  "cache_write": 128178, "total": 3490835
}
```

`models` comes from `daily_model_tokens`, one row per tool, day and model,
with its estimated cost:

```json
{
  "provider": "claude_code", "date": "2026-10-01", "model": "Opus 5.5",
  "input": 412, "output": 28247, "cache_read": 3357968,
  "cache_write": 128178, "total": 3490835, "cost_usd": 1.27
}
```

`costs` is today only, one entry per model:

```json
{
  "provider": "claude_code", "model": "Opus 5.5",
  "total": 3490835, "cost_usd": 1.27
}
```

`sessions` (v6) comes from `session_model_tokens`: the range's dearest
sessions, at most 100, each split by model, dearest first. A subagent's tokens
count towards the session that ran it. `last_date` is the session's last day
in the range with tokens. `title`, `project`, `cwd` and `surface` come from
`session_meta`; a session whose transcript is gone is named by its id. Session
rows hold chat titles, so the engine drops them once they are older than the
history (90 days). Older clients ignore the field.

`bots` (v6) is Grok Bot's own ranking, for the unscoped dashboard only: one
entry per bot with a local transcript, busiest first. Grok Bot records no
per-bot counters, so an entry's `messages` counts the transcript's entries
over the range and `tokens` estimates a quarter of their text's characters;
`routines` lists the bot's automations as last changed, and an entry carries
the same `avatar_shape`/`avatar_color` its chats do. Older clients ignore
the field.

`get_dashboard` can narrow the whole dashboard. With a `search`, only the
sessions that carry every word of it (case aside) in their title, project,
folder, id or a model's name count; with a `project` (a name from
`projects`), only the sessions run there. Then `points`, `models`, `costs`
and `total_usd` are summed from those sessions' rows instead of the daily
tables, so they cover Claude Code alone, and `sessions` is every match in
the range, dearest first, still at most 100: a cheap session is found too.
The engine reads at most 8 words from 200 characters and sends back what it
read as `search` and `project`, so a client knows what the numbers answer;
both are left out when empty. `projects` is every project in the range,
dearest first, with its `sessions`, `total` and `cost_usd`, whatever the
scope: what a client offers to narrow to. A `session` (an id from
`sessions`) narrows the numbers further, to that one session, but not
`sessions` itself, so a client can still offer the others; it is echoed
like the rest.

`suggestions` are what to change, from local rules over the sessions the
numbers cover (every one in scope, not only the first 100) and the live chats
among them, likeliest saving first, at most 5. Each has a `kind`, a `title`
and a `detail` to show as they are, the `provider`, the `sessions` it is about
(dearest first) and, when it can be told, `saving_usd`: roughly what following
it would have saved over the range at list prices. Kinds so far:
`model_choice` (small jobs, under 20k output tokens, on Opus or Fable; saving
against Sonnet 5.5), `cache_churn` (sessions that rebuild their prompt cache
more than they reuse it; half the extra cost of those writes), `long_session`
(30M+ tokens of history re-read) and `context_full` (a live chat 80%+ full).
A client should show an unknown kind like any other.

```json
{
  "provider": "claude_code", "id": "3f1c9a52-…", "title": "Sidebar resize performance",
  "project": "omega-zap", "cwd": "/home/me/omega-zap", "surface": "VS Code",
  "last_date": "2026-10-01", "input": 412, "output": 28247,
  "cache_read": 3357968, "cache_write": 128178, "total": 3514805, "cost_usd": 1.27,
  "models": [{ "model": "Opus 5.5", "input": 412, "output": 28247,
    "cache_read": 3357968, "cache_write": 128178, "total": 3514805, "cost_usd": 1.27 }]
}
```

`total_usd` is the sum over `costs`. All costs are estimates from a static
per-model price table (cache-aware) — never a bill.

## Provider ids

Ids are strings; the engine's registry currently fetches `cursor` ·
`claude_code` · `copilot` · `grok_bot` · `codex` ·
`opencode` · `antigravity` · `kimi` · `apify` · `devin` · `amp` ·
`kiro` · `kilo` · `glm` · `command_code`, with `claude_web` · `chatgpt_web` · `gemini_web`
reserved for future shells. `claude_code` also stands for Claude Desktop and
`grok_bot` for the Grok CLI: `claude_desktop` and `grok` are no longer listed, and
a config that names them is folded into the two. A shell reads the live list from a snapshot's
`providers`.

A Claude Code or Codex account kept in `~/.claude-<slug>` or `~/.codex-<slug>`
is listed after its base provider with the id `<base>-<slug>` (`claude_code-work`,
`codex-client`) and a display name such as `Claude Code (work)`. Its usage,
chats, sessions and token history carry that id; switching the base id off
disables the accounts too.

## Hook HTTP (localhost)

`POST http://127.0.0.1:17337/hooks/session`

```json
{ "provider": "claude_code", "kind": "busy|waiting_you|idle", "label": "optional" }
```

Only local tools may post, never a web page. A request must send
`Content-Type: application/json` (otherwise `415`), a `Host` of
`127.0.0.1:17337` or `localhost:17337`, and no `Origin` header (otherwise
`403`). curl does all of that by default once given the content type.

`analyze_usage` asks Claude, through the user's own `claude` command and
subscription, for advice on the sessions a `get_dashboard` with the same
scope covers, read the same way (search words, project and session trimmed
and bounded). The engine sends only numbers: totals and ratios, cost per model
and per day, the median output, the dearest ten sessions as `S1`…`S10` with
their models and token kinds, and which local rules fired. No title, folder,
project name, id or chat text is sent. `claude -p` runs with no tools, no MCP
servers, only project settings (so no user hooks), in an empty folder of its
own, without saving the session, and without inherited `CLAUDE*` variables;
the summary goes on stdin. Every subscribed shell hears `usage_analysis`:
`running` at once, then `done` with `text` in Markdown, or `failed` with
`text` saying why (no sessions, `claude` missing or signed out, a timeout
after 3 minutes, or one already running: one at a time). Each answer carries
the `request` id it answers, as the asking shell sent it (up to 64
characters), so a shell keeps only answers to its own request, and drops
them once its scope changes. The rules and the analysis read Claude Code's
sessions only; the engine drops any other tool's rows before it builds the
summary.
