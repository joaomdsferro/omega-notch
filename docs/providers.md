# Providers

Where each tool's numbers come from. Everything except the usage endpoints is read from local files, read-only.

| | Limits | Live sessions | Chats | Tokens |
|---|---|---|---|---|
| **Claude** (Claude Code, Claude Desktop) | OAuth usage endpoint with Claude Code's sign-in (from the login Keychain on macOS); without one, `~/.config/Claude/plan-usage-history.json`, which has no reset times | `~/.claude/sessions/*.json` | `~/.claude/projects/**/*.jsonl` | the same transcripts |
| **Cursor** | usage summary endpoint | composer live flags + open agent transcripts (`turn_ended`) | `composerHeaders` + `composerData` model in `state.vscdb` | usage-events API (in/out/cache); context % and lines on chats |
| **GitHub Copilot** | `copilot_internal/user` endpoint (premium requests, or chat/completions on Free) | VS Code Copilot Chat transcripts (best effort) | — | — |
| **Codex** | `wham/usage` endpoint (5h + weekly, or monthly on Free) with the ChatGPT sign-in from `~/.codex/auth.json` | — | `~/.codex/session_index.jsonl` + rollout `session_meta` / `turn_context` (incl. model) | — |
| **OpenCode** | the sub-provider's own limits when known (Anthropic, GitHub Copilot); its local data otherwise | — | `~/.local/share/opencode/opencode.db` (model per session) | the same database, last 7 days |
| **Grok** (Grok Bot, Grok CLI) | `GetSandUsageStatus` on Cursor's dashboard API (weekly included usage), with your Cursor sign-in; without one, `cli-chat-proxy.grok.com` credits with the Grok CLI's `~/.grok/auth.json` (renewed in memory) or the sign-in made from the notch | the roster's last activity vs your last look (best effort: working until a reply becomes unread) | the sand store's bot roster (`~/.config/Grok Bot/sand-client-persistence`), name, last message and unread mark per bot | — |
| **Antigravity** | `agy usage --output-format json` (5h + weekly, for Gemini and for the Claude and GPT models), at most every 2 minutes | — | — | — |
| **Kimi** | `api.kimi.com/coding/v1/usages` with the Kimi Code CLI's OAuth session (`~/.kimi-code/credentials/kimi-code.json`) | — | — | — |
| **Amp** | `ampcode.com/api/internal` balance, with the Amp CLI's key (`~/.local/share/amp/secrets.json`) | — | — | — |
| **Apify** | `api.apify.com/v2/users/me/limits` (monthly spend against the account cap), with `APIFY_TOKEN` or `~/.apify/auth.json` | — | — | — |
| **Kiro** | `kiro-cli chat --no-interactive /usage`, parsed from its card | — | — | — |
| **Kilo** | `api.kilo.ai` coding-plan windows and credit balance, with the Kilo CLI's sign-in (`~/.local/share/kilo/auth.json`) | — | — | — |
| **GLM** | Z.ai's quota monitor, with a GLM Coding Plan key from `~/.claude/settings.json` or opencode's sign-in | — | — | — |
| **Command Code** | `/alpha` usage, credits and subscription, with `~/.commandcode/auth.json` | — | — | — |
| **Devin** | `GetUserStatus`, with Devin Desktop's store or `devin auth login`'s credentials | — | — | — |

Two tools on the same plan share a ring. The first one's numbers are shown, and the second's stand in
only while the first has no sign-in. Settings → Notch → Shared logos picks how the ring shows both.

Claude Code and Codex accounts kept apart in `~/.claude-<name>` and `~/.codex-<name>` get their own
ring, their own chats and their own token totals: the id is `claude_code-<name>` or `codex-<name>`,
and switching the base provider off switches its accounts off too. On macOS a Claude Code profile
signed in through Keychain storage is not found; sign it in with `CLAUDE_CONFIG_DIR=~/.claude-<name>`
so Claude Code writes `.credentials.json` there.

On macOS, the folders under `~/.config` in this table are under `~/Library/Application Support`
instead, such as `~/Library/Application Support/Claude` and `~/Library/Application Support/Cursor`.

Grok Bot runs on Cursor's backend and keeps its own token in the system keyring, so its ring uses the
Cursor account signed in to `state.vscdb`. It fills in when Cursor and Grok Bot use the same account.

Without that account, open Settings and click **Sign in to Grok**. x.ai's page opens with the code filled in;
check that it matches, confirm, and the ring fills in. Nothing has to be installed. An x.ai sign-in the
Grok CLI saved in `~/.grok/auth.json` goes first while it works. Newer Grok CLIs sign in with a Cursor
account instead, which the notch does not read from that file.

To sign in to Copilot, open Settings and click **Sign in to GitHub Copilot**. GitHub's page opens with
the code already on the clipboard; paste it, confirm, and the ring fills in. A sign-in another Copilot
client already saved is picked up as well: `~/.config/github-copilot/apps.json` / `hosts.json`
(copilot.vim, copilot.lua, JetBrains) or `~/.local/share/opencode/auth.json`.

Codex's ring uses the ChatGPT sign-in Codex already saved in `~/.codex/auth.json` (or `$CODEX_HOME`),
read-only. Codex refreshes that token itself; if it has expired, opening Codex once brings the ring back.

Antigravity's ring asks its CLI, `agy`, which has to be installed and signed in; the Antigravity app
on its own is not enough. The models with the most used limit come first.

OpenCode's data lives in `~/.local/share/opencode/opencode.db`, read-only: its sessions, the model each
turn ran on, and token counts. The ring follows the sub-provider of your latest session — Anthropic and
GitHub Copilot limits come from their own endpoints using the sign-ins OpenCode saved in `auth.json`,
while every other sub-provider (opencode zen, OpenRouter, …) falls back to the local usage of the last
7 days, labelled with the model and who it bills.
