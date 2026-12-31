//! Signing in to Grok from the notch, with x.ai's OAuth device flow (RFC 8628).
//!
//! x.ai hands out a short code, the user confirms it in the browser, and the
//! tokens that come back are kept in our own data dir, in the shape of the
//! Grok CLI's `auth.json` so that one reader serves both files. The client id
//! is the Grok CLI's public one (`xai-grok-login` in xai-org/grok-build): the
//! usage endpoint takes only tokens with its `grok-cli:access` scope.

use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;

use crate::paths;

pub(crate) const ISSUER: &str = "https://auth.x.ai";
pub(crate) const TOKEN_URL: &str = "https://auth.x.ai/oauth2/token";
const CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
const DEVICE_CODE_URL: &str = "https://auth.x.ai/oauth2/device/code";
const SCOPE: &str = "openid profile offline_access grok-cli:access";

#[derive(Deserialize)]
pub struct DeviceCode {
    device_code: String,
    pub user_code: String,
    verification_uri: String,
    /// The same page with the code already filled in.
    verification_uri_complete: Option<String>,
    expires_in: u64,
    /// RFC 8628: five seconds when the server does not say.
    #[serde(default = "default_interval")]
    interval: u64,
}

fn default_interval() -> u64 {
    5
}

impl DeviceCode {
    pub fn expires_at(&self) -> DateTime<Utc> {
        Utc::now() + chrono::Duration::seconds(self.expires_in as i64)
    }

    /// The page to open. The shells hand it to the browser as it is, so only
    /// an https page of x.ai's own counts.
    pub fn verification_page(&self) -> anyhow::Result<&str> {
        self.verification_uri_complete
            .iter()
            .chain([&self.verification_uri])
            .map(String::as_str)
            .find(|uri| is_xai_page(uri))
            .ok_or_else(|| anyhow::anyhow!("Unexpected sign-in page from x.ai"))
    }
}

fn is_xai_page(uri: &str) -> bool {
    reqwest::Url::parse(uri).is_ok_and(|url| {
        url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|host| host == "x.ai" || host.ends_with(".x.ai"))
    })
}

/// What the token endpoint hands out.
pub(crate) struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: DateTime<Utc>,
}

impl Tokens {
    pub(crate) fn from_response(body: &Value) -> Option<Self> {
        let text = |key: &str| {
            body.get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        // `auth.x.ai` says six hours; an issuer that does not say gets an hour,
        // sooner than any lifetime seen, rather than a token trusted past it.
        let lifetime = body
            .get("expires_in")
            .and_then(Value::as_f64)
            .unwrap_or(3600.0);
        Some(Self {
            access_token: text("access_token")?,
            refresh_token: text("refresh_token"),
            expires_at: Utc::now() + chrono::Duration::milliseconds((lifetime * 1000.0) as i64),
        })
    }
}

fn client() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(crate::USER_AGENT)
        .timeout(Duration::from_secs(20))
        .build()?)
}

pub async fn request_device_code() -> anyhow::Result<DeviceCode> {
    let response = client()?
        .post(DEVICE_CODE_URL)
        .header("Accept", "application/json")
        .form(&[("client_id", CLIENT_ID), ("scope", SCOPE)])
        .send()
        .await?
        .error_for_status()?;
    Ok(response.json().await?)
}

enum Poll {
    Done(Tokens),
    Pending,
    SlowDown,
}

fn read_poll(body: &Value) -> anyhow::Result<Poll> {
    if let Some(tokens) = Tokens::from_response(body) {
        return Ok(Poll::Done(tokens));
    }
    match body.get("error").and_then(Value::as_str) {
        Some("authorization_pending") => Ok(Poll::Pending),
        Some("slow_down") => Ok(Poll::SlowDown),
        Some("expired_token") => anyhow::bail!("The code expired — try signing in again"),
        Some("access_denied") => anyhow::bail!("Sign-in was cancelled on x.ai"),
        Some(other) => anyhow::bail!(
            "x.ai refused the sign-in: {}",
            body.get("error_description")
                .and_then(Value::as_str)
                .unwrap_or(other)
        ),
        None => anyhow::bail!("Unexpected answer from x.ai"),
    }
}

/// Waits until the user confirms the code in the browser.
pub(crate) async fn wait_for_token(code: &DeviceCode) -> anyhow::Result<Tokens> {
    let client = client()?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(code.expires_in);
    let mut interval = Duration::from_secs(code.interval.max(1));

    loop {
        tokio::time::sleep(interval).await;
        if tokio::time::Instant::now() >= deadline {
            anyhow::bail!("The code expired — try signing in again");
        }

        let answer = client
            .post(TOKEN_URL)
            .header("Accept", "application/json")
            .form(&[
                ("client_id", CLIENT_ID),
                ("device_code", code.device_code.as_str()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send()
            .await;
        // The code lives for half an hour: a dropped connection or a server
        // hiccup in that time is no reason to start over.
        let response = match answer {
            Ok(response) if !response.status().is_server_error() => response,
            _ => continue,
        };
        match read_poll(&response.json().await?)? {
            Poll::Done(tokens) => return Ok(tokens),
            Poll::Pending => {}
            Poll::SlowDown => interval += Duration::from_secs(5),
        }
    }
}

/// Whether the user signed in from the notch.
pub fn signed_in() -> bool {
    paths::grok_token_file().is_file()
}

pub(crate) fn save_credentials(tokens: &Tokens) -> anyhow::Result<()> {
    save_to(&paths::grok_token_file(), tokens)
}

/// Keeps the tokens readable by the user only, and swaps the file in whole:
/// a renewal cut short must not lose the sign-in.
fn save_to(path: &Path, tokens: &Tokens) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        paths::create_private_dir(parent)?;
    }
    let body = serde_json::json!({
        format!("{ISSUER}::{CLIENT_ID}"): {
            "key": tokens.access_token,
            "refresh_token": tokens.refresh_token,
            "oidc_client_id": CLIENT_ID,
            "oidc_issuer": ISSUER,
            "expires_at": tokens.expires_at.to_rfc3339(),
        }
    });
    let partial = path.with_extension("json.new");
    // The mode only applies to a file created here, so not to a leftover one.
    let _ = std::fs::remove_file(&partial);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&partial)?
        .write_all(body.to_string().as_bytes())?;
    std::fs::rename(&partial, path)?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt as _;

    /// Saves a sign-in under a folder of the test's own, for the reader's test.
    pub(crate) fn saved_file(name: &str, tokens: &Tokens) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("omega-grok-{name}-{}", std::process::id()));
        let path = dir.join("grok.json");
        save_to(&path, tokens).unwrap();
        path
    }

    #[test]
    fn the_saved_file_is_private_even_when_replaced() {
        let mut tokens = Tokens::from_response(&json!({"access_token": "a"})).unwrap();
        let path = saved_file("mode", &tokens);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        tokens.access_token = "b".into();
        save_to(&path, &tokens).unwrap();

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(std::fs::read_to_string(&path).unwrap().contains("\"b\""));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn polling_goes_on_only_while_the_answer_is_pending() {
        let poll = |body: Value| read_poll(&body);
        assert!(matches!(
            poll(json!({"error": "authorization_pending"})),
            Ok(Poll::Pending)
        ));
        assert!(matches!(
            poll(json!({"error": "slow_down"})),
            Ok(Poll::SlowDown)
        ));
        for error in ["expired_token", "access_denied", "invalid_client"] {
            assert!(poll(json!({ "error": error })).is_err());
        }
        assert!(poll(json!({})).is_err());

        let Ok(Poll::Done(tokens)) = poll(json!({
            "access_token": "a", "refresh_token": "r", "expires_in": 21600
        })) else {
            panic!("expected tokens");
        };
        assert_eq!(tokens.refresh_token.as_deref(), Some("r"));
        assert!(tokens.expires_at > Utc::now() + chrono::Duration::hours(5));
    }

    #[test]
    fn only_a_page_of_x_ai_is_opened() {
        let code = |complete: &str, plain: &str| -> DeviceCode {
            serde_json::from_value(json!({
                "device_code": "d", "user_code": "ABCD-1234", "expires_in": 1800,
                "verification_uri": plain, "verification_uri_complete": complete
            }))
            .unwrap()
        };
        let plain = "https://accounts.x.ai/oauth2/device";
        let filled = "https://accounts.x.ai/oauth2/device?user_code=ABCD-1234";
        assert_eq!(code(filled, plain).verification_page().unwrap(), filled);
        assert_eq!(
            code("https://evil-x.ai/", plain)
                .verification_page()
                .unwrap(),
            plain
        );
        assert!(code("file:///etc/passwd", "http://x.ai/")
            .verification_page()
            .is_err());
    }
}
