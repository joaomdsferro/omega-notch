//! Google Antigravity, through its own CLI: `agy usage` prints the account's
//! quota as JSON and exits, without a chat turn. The CLI does the signing in,
//! so no token is read here.

use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use tokio::process::Command;

use super::cli;
use super::traits::{Provider, ProviderError};
use crate::protocol::{Fidelity, ProviderId, ReadingStatus, UsageReading, UsageWindow};

/// It takes about four seconds; a wedged process must not hold a refresh open.
const TIMEOUT: Duration = Duration::from_secs(20);

/// Every run starts the whole CLI, about a second of CPU, while the poll comes
/// round every 30 seconds with an agent at work.
const REUSE_FOR: Duration = Duration::from_secs(120);

static LAST: Mutex<Option<(Instant, UsageReading)>> = Mutex::new(None);

pub struct AntigravityProvider;

impl Provider for AntigravityProvider {
    fn id(&self) -> ProviderId {
        ProviderId::Antigravity
    }
}

impl AntigravityProvider {
    pub async fn fetch(&self) -> Result<UsageReading, ProviderError> {
        if let Some(reading) = recent() {
            return Ok(reading);
        }
        let binary = cli::locate("agy")
            .ok_or_else(|| ProviderError::Unsupported(ProviderId::Antigravity))?;
        let reading = run_usage(&binary).await?;
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), reading.clone()));
        Ok(reading)
    }
}

pub(super) fn detected() -> bool {
    cli::locate("agy").is_some()
}

fn recent() -> Option<UsageReading> {
    let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let (at, reading) = last.as_ref()?;
    (at.elapsed() < REUSE_FOR && !rolled_over(reading, Utc::now())).then(|| reading.clone())
}

/// A window has reset since the reading, so its numbers no longer hold.
fn rolled_over(reading: &UsageReading, now: DateTime<Utc>) -> bool {
    reading
        .windows
        .iter()
        .any(|window| window.resets_at.is_some_and(|at| at <= now))
}

async fn run_usage(binary: &Path) -> Result<UsageReading, ProviderError> {
    // Without a log file of its own, every run would leave one behind in
    // `~/.gemini/antigravity-cli/log`.
    let child = Command::new(binary)
        .args([
            "--log-file",
            "/dev/null",
            "usage",
            "--output-format",
            "json",
        ])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();

    let output = tokio::time::timeout(TIMEOUT, child)
        .await
        .map_err(|_| ProviderError::Message("agy usage timed out".into()))?
        .map_err(|e| ProviderError::Other(e.into()))?;

    parse_usage(
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    )
}

#[derive(Deserialize)]
struct Reply {
    command: ReplyCommand,
}

#[derive(Deserialize)]
struct ReplyCommand {
    data: Quota,
}

#[derive(Deserialize)]
struct Quota {
    #[serde(default)]
    groups: Vec<Group>,
}

/// Models that share their limits: Gemini's own, and the Claude and GPT ones.
#[derive(Deserialize)]
struct Group {
    #[serde(default)]
    name: String,
    #[serde(default)]
    buckets: Vec<Bucket>,
}

#[derive(Deserialize)]
struct Bucket {
    #[serde(default)]
    name: String,
    #[serde(default)]
    window: String,
    remaining_fraction: Option<f64>,
    reset_time: Option<DateTime<Utc>>,
}

fn parse_usage(stdout: &str, stderr: &str) -> Result<UsageReading, ProviderError> {
    let Ok(reply) = serde_json::from_str::<Reply>(stdout.trim()) else {
        return Err(failure(stdout, stderr));
    };

    let mut groups: Vec<Vec<UsageWindow>> = reply
        .command
        .data
        .groups
        .into_iter()
        .map(group_windows)
        .filter(|windows| !windows.is_empty())
        .collect();
    // The ring's readout is the first two windows and its gauge the tightest
    // one: the most used group leads, so that both speak of the same models.
    groups.sort_by(|a, b| most_used(b).total_cmp(&most_used(a)));
    let windows: Vec<UsageWindow> = groups.into_iter().flatten().collect();

    if windows.is_empty() {
        return Err(ProviderError::Message(
            "Antigravity reported no usage limits".into(),
        ));
    }

    Ok(UsageReading {
        provider: ProviderId::Antigravity,
        display_name: ProviderId::Antigravity.display_name().to_string(),
        fidelity: Fidelity::Official,
        status: ReadingStatus::Ok,
        windows,
        fetched_at: Utc::now(),
        message: None,
    })
}

/// No quota came back: signed out, or whatever the CLI said went wrong.
fn failure(stdout: &str, stderr: &str) -> ProviderError {
    let said = format!("{stdout}\n{stderr}");
    if said.to_lowercase().contains("sign in") {
        return ProviderError::NeedsAuth("Antigravity is signed out — run `agy` to sign in".into());
    }
    let error = stderr
        .lines()
        .find_map(|line| line.trim().strip_prefix("Error: "));
    ProviderError::Message(match error {
        Some(error) => format!("agy usage: {error}"),
        None => "agy usage gave no quota; `agy update` may help".into(),
    })
}

fn group_windows(group: Group) -> Vec<UsageWindow> {
    let models = group
        .name
        .strip_suffix(" Models")
        .or_else(|| group.name.strip_suffix(" models"))
        .unwrap_or(&group.name);

    let mut buckets = group.buckets;
    // The shorter window first, as for every other provider.
    buckets.sort_by_key(|bucket| bucket.window != "5h");
    buckets
        .into_iter()
        .filter_map(|bucket| {
            // The CLI leaves empty fields out, and nothing remaining is one: a
            // window with a reset but no fraction is used up, not unknown.
            let remaining = bucket
                .remaining_fraction
                .or(bucket.reset_time.map(|_| 0.0))?;
            let used_pct = ((1.0 - remaining) * 100.0).clamp(0.0, 100.0);
            let limit = match bucket.window.as_str() {
                "5h" => "5-hour limit",
                "weekly" => "weekly limit",
                _ => bucket
                    .name
                    .strip_suffix(" Remaining")
                    .unwrap_or(&bucket.name),
            };
            Some(UsageWindow {
                label: format!("{models} {limit}").trim().to_string(),
                used_pct,
                // An untouched window only starts with its first use; until
                // then its reset moves along with the clock.
                resets_at: bucket.reset_time.filter(|_| used_pct > 0.0),
            })
        })
        .collect()
}

fn most_used(windows: &[UsageWindow]) -> f64 {
    windows.iter().map(|w| w.used_pct).fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `agy usage --output-format json` from 1.6.6, with the fractions filled in.
    fn reply(gemini_weekly: f64, gemini_5h: f64, others_5h: f64) -> String {
        format!(
            r#"{{"conversation_id":"","status":"SUCCESS","response":"","command":{{"name":"usage","data":{{
            "description":"Within each group, models share a weekly limit and a 5-hour limit.",
            "groups":[
              {{"name":"Gemini Models","description":"","buckets":[
                {{"id":"gemini-weekly","name":"Weekly Limit Remaining","window":"weekly",
                  "remaining_fraction":{gemini_weekly},"reset_time":"2027-01-06T18:25:01Z"}},
                {{"id":"gemini-5h","name":"Five Hour Limit Remaining","window":"5h",
                  "remaining_fraction":{gemini_5h},"reset_time":"2026-12-30T23:25:01Z"}}]}},
              {{"name":"Claude and GPT models","description":"","buckets":[
                {{"id":"3p-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":1}},
                {{"id":"3p-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":{others_5h}}}]}}
            ]}}}}}}"#
        )
    }

    fn labels(reading: &UsageReading) -> Vec<&str> {
        reading.windows.iter().map(|w| w.label.as_str()).collect()
    }

    #[test]
    fn reads_what_is_used_from_what_remains() {
        let reading = parse_usage(&reply(0.75, 0.4, 1.0), "").unwrap();
        assert_eq!(
            labels(&reading),
            [
                "Gemini 5-hour limit",
                "Gemini weekly limit",
                "Claude and GPT 5-hour limit",
                "Claude and GPT weekly limit",
            ]
        );
        assert!((reading.windows[0].used_pct - 60.0).abs() < 0.001);
        assert!((reading.windows[1].used_pct - 25.0).abs() < 0.001);
        assert!(reading.windows[0].resets_at.is_some());
        assert_eq!(reading.windows[2].used_pct, 0.0);
    }

    #[test]
    fn the_most_used_group_leads() {
        let reading = parse_usage(&reply(0.9, 0.9, 0.2), "").unwrap();
        assert_eq!(labels(&reading)[0], "Claude and GPT 5-hour limit");
        assert_eq!(labels(&reading)[2], "Gemini 5-hour limit");
    }

    #[test]
    fn a_missing_fraction_is_used_up_only_with_a_reset() {
        let json = reply(0.75, 0.4, 0.5)
            .replace(r#""remaining_fraction":0.4,"#, "")
            .replace(r#","remaining_fraction":0.5"#, "");
        let reading = parse_usage(&json, "").unwrap();
        assert_eq!(
            labels(&reading),
            [
                "Gemini 5-hour limit",
                "Gemini weekly limit",
                "Claude and GPT weekly limit",
            ]
        );
        assert_eq!(reading.windows[0].used_pct, 100.0);
        assert!(reading.windows[0].resets_at.is_some());
    }

    #[test]
    fn an_untouched_window_has_no_reset() {
        let reading = parse_usage(&reply(1.0, 1.0, 1.0), "").unwrap();
        assert_eq!(reading.windows.len(), 4);
        assert!(reading.windows.iter().all(|w| w.resets_at.is_none()));
    }

    #[test]
    fn a_signed_out_cli_is_needs_auth() {
        let stderr = "Error: Please sign in to view account usage. Launch the CLI without arguments to sign in.";
        assert!(matches!(
            parse_usage("", stderr),
            Err(ProviderError::NeedsAuth(_))
        ));
    }

    #[test]
    fn a_failure_keeps_what_the_cli_said() {
        let Err(ProviderError::Message(message)) = parse_usage("", "Error: no network\n") else {
            panic!("expected a message");
        };
        assert_eq!(message, "agy usage: no network");
        assert!(parse_usage(r#"{"command":{"data":{"groups":[]}}}"#, "").is_err());
    }

    #[test]
    fn a_reading_is_not_reused_past_a_reset() {
        let reading = parse_usage(&reply(0.75, 0.4, 1.0), "").unwrap();
        let reset = reading.windows[0].resets_at.unwrap();
        assert!(!rolled_over(&reading, reset - chrono::Duration::minutes(1)));
        assert!(rolled_over(&reading, reset));
    }
}
