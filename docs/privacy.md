# Privacy

- Everything except the usage endpoints is read from local files, read-only.
- Network requests go to each tool's own usage endpoint, with the sign-in that tool already saved;
  to GitHub for the update check (below); and, only when you press "Ask Claude" in the
  dashboard, to Anthropic through your own `claude` command (see below). Nothing goes to a server
  of ours, because there is none.
- On macOS, the Claude Code sign-in is read from the login Keychain through `/usr/bin/security`,
  the tool Claude Code itself saves and reads it with. The token is only held in memory.
- On macOS, the downloaded app also checks GitHub once a day for a newer release (you can switch
  that off in Settings → General). It asks before installing anything, and installs only updates
  signed with the project's key. The check sends nothing about you or your usage.
- On Linux, the notch asks GitHub once a day which release is the latest, and tells you when there is
  a newer one (you can switch that off in Settings → General). It downloads and installs nothing. The
  request says only that it comes from Omega Notch. When it last checked is kept in
  `~/.config/omega-notch/plasma.ini`.
- The Copilot sign-in made through the notch is kept in `~/.local/share/omega-notch/copilot.json`
  (mode 600). The Grok one is x.ai's own OAuth device flow: you confirm a code on x.ai's page, and the
  access and refresh tokens it returns are kept in `grok.json` in the same folder (mode 600), renewed
  there, and sent only to `auth.x.ai` and Grok's usage endpoint. Settings live in
  `~/.config/omega-notch/config.json`. On macOS they are all in `~/Library/Application Support/omega-notch`.
- The dashboard's daily token history is kept in `history.db`, in the same folder as the Copilot
  sign-in: token counts per day and model, and per Claude Code session with its title, project
  folder and where it ran. No chat content is kept. Session rows are deleted once they are more than
  90 days old.
- Which finished chats you have read is kept in `seen.json` in the same folder (mode 600): chat ids
  and when you last looked at each, for 30 days. On macOS, while a finished chat is still to read
  and you are using the Mac, the app tells the engine which app is in front and, with
  Accessibility, its window's title, so it can tell when you are looking at that chat. That
  stays on your Mac, goes no further than the engine, and is not stored.
- "Ask Claude" in the dashboard's Suggestions sends Anthropic, through your own `claude` command,
  only numbers: totals, ratios, models, cost per day and the dearest sessions as S1, S2… No title,
  folder, project name or chat text. It runs with no tools and does not save a session. Nothing is
  sent unless you press it.
- "Answer from the notch" (Linux, off by default, in Settings → General) adds a hook to
  `~/.claude/settings.json`, and takes it out when you switch it off. Claude Code then sends each
  permission request, with the command or edit it is about, to the engine on your computer. It is
  held in memory until it is answered, and is not stored, logged or sent anywhere. The hook's address
  carries a random key, kept in `hook-key` in the same folder as the Copilot sign-in (mode 600), so
  that the engine takes requests only from your own Claude Code.
- The hook server listens on `127.0.0.1` only.
