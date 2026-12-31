use std::fmt::Write as _;

use crate::config::AppConfig;
use crate::paths;
use crate::protocol::ProviderId;
use crate::providers;
use crate::sessions;

pub async fn run_doctor() -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Omega Notch doctor");
    let _ = writeln!(out, "=================");
    let _ = writeln!(out, "socket: {}", paths::socket_path().display());
    let _ = writeln!(out, "config: {}", paths::config_file().display());
    let _ = writeln!(out, "data:   {}", paths::app_data_dir().display());
    let _ = writeln!(out);

    let config = AppConfig::load();
    let _ = writeln!(
        out,
        "edge={:?} size={:?} peek={}s",
        config.edge, config.size, config.peek_seconds
    );
    let _ = writeln!(out);

    for provider in providers::catalog() {
        let id = provider.id();
        let enabled = config.provider_enabled(id);
        let _ = writeln!(out, "[{}] enabled={enabled}", provider.display_name());
        match id.as_str() {
            "cursor" => {
                let db = paths::cursor_state_db();
                let _ = writeln!(
                    out,
                    "  state.vscdb: {} exists={}",
                    db.display(),
                    db.exists()
                );
            }
            "claude_code" => {
                let creds = paths::claude_credentials();
                let _ = writeln!(
                    out,
                    "  credentials: {} exists={}",
                    creds.display(),
                    creds.exists()
                );
                #[cfg(target_os = "macos")]
                let _ = writeln!(
                    out,
                    "  keychain: \"{}\" exists={}",
                    paths::CLAUDE_KEYCHAIN_SERVICE,
                    crate::platform::keychain_item_exists(paths::CLAUDE_KEYCHAIN_SERVICE)
                );
                let projects = paths::claude_projects();
                let _ = writeln!(
                    out,
                    "  projects: {} exists={}",
                    projects.display(),
                    projects.exists()
                );
                let dir = paths::claude_desktop_dir();
                let _ = writeln!(out, "  desktop: {} exists={}", dir.display(), dir.exists());
            }
            "copilot" => {
                let dir = paths::github_copilot_dir();
                let _ = writeln!(
                    out,
                    "  github-copilot: {} exists={}",
                    dir.display(),
                    dir.exists()
                );
                let opencode = paths::opencode_auth();
                let _ = writeln!(
                    out,
                    "  opencode auth: {} exists={}",
                    opencode.display(),
                    opencode.exists()
                );
            }
            "grok_bot" => {
                let dir = paths::grok_bot_dir();
                let auth = paths::grok_auth();
                let _ = writeln!(
                    out,
                    "  grok cli auth: {} exists={}",
                    auth.display(),
                    auth.exists()
                );
                let _ = writeln!(
                    out,
                    "  signed in from the notch: {}",
                    crate::grok_auth::signed_in()
                );
                let _ = writeln!(out, "  grokbot: {} exists={}", dir.display(), dir.exists());
                let db = paths::cursor_state_db();
                let _ = writeln!(
                    out,
                    "  cursor sign-in: {} exists={}",
                    db.display(),
                    db.exists()
                );
            }
            "codex" => {
                let auth = paths::codex_auth();
                let _ = writeln!(
                    out,
                    "  codex auth: {} exists={}",
                    auth.display(),
                    auth.exists()
                );
            }
            "opencode" => {
                let db = paths::opencode_db();
                let _ = writeln!(out, "  database: {} exists={}", db.display(), db.exists());
                let auth = paths::opencode_auth();
                let _ = writeln!(out, "  auth: {} exists={}", auth.display(), auth.exists());
            }
            _ => {}
        }

        if enabled {
            let reading = providers::fetch_provider(id.clone(), &config).await;
            let headline = reading
                .headline_pct()
                .map(|p| format!("{p:.1}%"))
                .unwrap_or_else(|| "—".into());
            let _ = writeln!(
                out,
                "  status={:?} fidelity={:?} headline={headline}",
                reading.status, reading.fidelity
            );
            if let Some(msg) = &reading.message {
                let _ = writeln!(out, "  message={msg}");
            }
            for w in &reading.windows {
                let reset = w
                    .resets_at
                    .map(|t| t.to_rfc3339())
                    .unwrap_or_else(|| "—".into());
                let _ = writeln!(
                    out,
                    "  window {:?} {:.1}% resets {}",
                    w.label, w.used_pct, reset
                );
            }
        }
        let _ = writeln!(out);
    }

    let sessions = sessions::summarize_sessions();
    let _ = writeln!(out, "Sessions");
    for (id, kind) in sessions {
        let _ = writeln!(out, "  {} -> {:?}", id.display_name(), kind);
    }

    let mut activity = crate::chats::ActivityIndex::new().scan(&config);
    if config.provider_enabled(&ProviderId::Cursor) {
        if let Some((stats, by_chat)) = crate::providers::cursor_token_activity().await {
            for chat in &mut activity.chats {
                if chat.provider == ProviderId::Cursor {
                    if let Some(tokens) = by_chat.get(&chat.id) {
                        chat.tokens = Some(*tokens);
                    }
                }
            }
            activity.tokens.push(stats);
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "Tokens");
    for stats in &activity.tokens {
        let _ = writeln!(
            out,
            "  {} today={} (in {} · out {} · cache read {} · cache write {}) week={}",
            stats.provider.display_name(),
            stats.today.total(),
            stats.today.input,
            stats.today.output,
            stats.today.cache_read,
            stats.today.cache_write,
            stats.week.total()
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "Recent chats");
    for chat in &activity.chats {
        let tokens = chat
            .tokens
            .map(|t| t.total().to_string())
            .unwrap_or_else(|| "—".into());
        let _ = writeln!(
            out,
            "  [{}] {:?} {} · {} · tokens={tokens}",
            chat.provider.display_name(),
            chat.state,
            chat.title,
            chat.project.as_deref().unwrap_or("—"),
        );
    }

    out
}
