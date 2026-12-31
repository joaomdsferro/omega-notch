//! Two tools that spend the same plan share one ring: Claude Code with Claude
//! Desktop, and Grok Bot with the Grok CLI. The second stands in while the
//! first has no sign-in to read; any other failure stays the first one's, so
//! that a network error does not swap one tool's numbers for the other's.

use super::{ClaudeCodeProvider, ClaudeDesktopProvider, GrokBotProvider, GrokProvider};
use super::{Provider, ProviderError};
use crate::protocol::{ProviderId, ReadingStatus, UsageReading};
use crate::{grok_auth, paths};

type Fetched = Result<UsageReading, ProviderError>;

pub(super) fn claude_detected() -> bool {
    paths::claude_home().is_dir() || paths::claude_desktop_dir().is_dir()
}

pub(super) async fn claude() -> Fetched {
    let first = ClaudeCodeProvider.fetch().await;
    let second = match &first {
        Err(ProviderError::NeedsAuth(_)) if paths::claude_desktop_dir().is_dir() => {
            Some(ClaudeDesktopProvider.fetch().await)
        }
        _ => None,
    };
    let installed = paths::claude_home().is_dir();
    choose(ClaudeCodeProvider.id(), first, second, installed)
}

pub(super) fn grok_detected() -> bool {
    paths::grok_bot_dir().is_dir()
        || paths::grok_auth().parent().is_some_and(|dir| dir.is_dir())
        || grok_auth::signed_in()
}

pub(super) async fn grok() -> Fetched {
    let first = GrokBotProvider.fetch().await;
    let second = match &first {
        Err(ProviderError::NeedsAuth(_)) => Some(GrokProvider.fetch().await),
        _ => None,
    };
    // Whoever signed in from the notch wants to know how that sign-in is
    // doing, not that Grok Bot's is missing.
    let installed = paths::grok_bot_dir().is_dir() && !grok_auth::signed_in();
    choose(GrokBotProvider.id(), first, second, installed)
}

/// The second tool's reading only covers for the first when it is current:
/// old numbers would hide that the first one needs a sign-in. With the first
/// not installed, the second speaks for both, errors included.
fn choose(id: ProviderId, first: Fetched, second: Option<Fetched>, installed: bool) -> Fetched {
    let fetched = match second {
        Some(Ok(reading)) if !installed || reading.status == ReadingStatus::Ok => Ok(reading),
        Some(Err(error)) if !installed => Err(error),
        _ => first,
    };
    fetched.map(|reading| UsageReading {
        display_name: id.display_name().to_string(),
        provider: id,
        ..reading
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Fidelity, UsageWindow};
    use chrono::Utc;

    fn reading(id: ProviderId, status: ReadingStatus, used_pct: f64) -> Fetched {
        Ok(UsageReading {
            display_name: id.display_name().to_string(),
            provider: id,
            fidelity: Fidelity::Official,
            status,
            windows: vec![UsageWindow {
                label: "Weekly limit".into(),
                used_pct,
                resets_at: None,
            }],
            fetched_at: Utc::now(),
            message: None,
        })
    }

    fn signed_out() -> Fetched {
        Err(ProviderError::NeedsAuth("first".into()))
    }

    #[test]
    fn the_second_tool_covers_for_a_missing_sign_in_under_the_shared_id() {
        let desktop = reading(ProviderId::ClaudeDesktop, ReadingStatus::Ok, 7.0);
        let shown = choose(ProviderId::ClaudeCode, signed_out(), Some(desktop), true).unwrap();
        assert_eq!(shown.provider, ProviderId::ClaudeCode);
        assert_eq!(shown.display_name, "Claude");
        assert_eq!(shown.windows[0].used_pct, 7.0);
    }

    #[test]
    fn old_numbers_do_not_hide_a_missing_sign_in() {
        let old = || {
            Some(reading(
                ProviderId::ClaudeDesktop,
                ReadingStatus::Stale,
                7.0,
            ))
        };
        assert!(matches!(
            choose(ProviderId::ClaudeCode, signed_out(), old(), true),
            Err(ProviderError::NeedsAuth(_))
        ));
        // Without Claude Code they are all there is.
        assert!(choose(ProviderId::ClaudeCode, signed_out(), old(), false).is_ok());
    }

    #[test]
    fn the_message_is_the_installed_tools_own() {
        let second = || Some(Err(ProviderError::NeedsAuth("second".into())));
        for (installed, expected) in [(true, "first"), (false, "second")] {
            let Err(ProviderError::NeedsAuth(message)) =
                choose(ProviderId::GrokBot, signed_out(), second(), installed)
            else {
                panic!("expected a sign-in");
            };
            assert_eq!(message, expected);
        }
    }
}
