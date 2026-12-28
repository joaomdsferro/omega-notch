//! Claude Code's permission requests, answered from the notch.
//!
//! A `PermissionRequest` hook posts each request here and waits. Claude Code
//! shows its own prompt meanwhile, and whichever is answered first counts. It
//! does not tell the hook about an answer given in the terminal, so a request
//! is withdrawn once the session registry says the session stopped waiting.
//! A withdrawn request, or an engine that is not running, leaves the prompt
//! in the terminal as it was.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Context;
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tokio::sync::oneshot;

use crate::protocol::{PermissionRequest, ProviderId, SessionKind};

/// Where the engine listens for hooks. `OMEGA_NOTCH_HOOK_PORT` moves it, to
/// run a second engine next to an installed one.
pub fn hook_port() -> u16 {
    std::env::var("OMEGA_NOTCH_HOOK_PORT")
        .ok()
        .and_then(|port| port.parse().ok())
        .unwrap_or(17337)
}

fn hook_base() -> String {
    format!("http://127.0.0.1:{}/hooks/permission", hook_port())
}

/// Where the hook posts. The key says the request comes from this user's
/// Claude Code: any account on the computer can reach the port.
pub fn hook_url(key: &str) -> String {
    format!("{}?key={key}", hook_base())
}

/// The key kept at `path`, made on first use and readable only by its owner.
pub fn hook_key(path: &Path) -> anyhow::Result<String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let read = || {
        let key = std::fs::read_to_string(path).unwrap_or_default();
        let key = key.trim();
        (key.len() >= 32).then(|| key.to_string())
    };
    if let Some(key) = read() {
        return Ok(key);
    }
    let key = uuid::Uuid::new_v4().simple().to_string();
    let _ = std::fs::remove_file(path);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(key.as_bytes()))
        .context("could not save the hook's key")?;
    Ok(key)
}

const EVENT: &str = "PermissionRequest";
/// How long, in seconds, Claude Code lets the hook wait for you.
const HOOK_TIMEOUT: u64 = 3600;

/// The longest request shown whole. A longer one can only be answered in the
/// terminal: nothing is allowed here that was not shown in full.
const DETAIL_MAX: usize = 6000;
/// The longest rule offered; its words are shown whole too.
const RULE_MAX: usize = 160;
/// Requests held at once; more than this go to the terminal alone.
const PENDING_MAX: usize = 32;

/// How long the registry may take to say a session waits, after its request.
const REGISTRY_LAG_SECS: i64 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Allow,
    /// Allow, and keep the rule the request showed.
    Always,
    Deny,
}

impl Answer {
    /// The hook's reply, as Claude Code reads it. `rule` is the request's own.
    pub fn to_hook_output(self, rule: Option<Value>) -> Value {
        let decision = match self {
            Answer::Always => json!({
                "behavior": "allow",
                "updatedPermissions": rule.into_iter().collect::<Vec<_>>(),
            }),
            Answer::Allow => json!({ "behavior": "allow" }),
            Answer::Deny => {
                json!({ "behavior": "deny", "message": "The user denied this from Omega Notch." })
            }
        };
        json!({ "hookSpecificOutput": { "hookEventName": EVENT, "decision": decision } })
    }
}

#[derive(Debug, Deserialize)]
struct HookInput {
    session_id: String,
    #[serde(default)]
    cwd: String,
    tool_name: String,
    #[serde(default)]
    tool_input: Map<String, Value>,
    #[serde(default)]
    permission_suggestions: Vec<Value>,
}

/// The first rule Claude Code offers to keep, and what it grants, in words.
/// Its other offers, such as accepting every edit, reach further than the
/// request on screen and stay in the terminal.
fn offered_rule(suggestions: &[Value]) -> Option<(Value, String)> {
    suggestions.iter().find_map(|offer| {
        let is = |key: &str, value: &str| offer.get(key).and_then(Value::as_str) == Some(value);
        if !is("type", "addRules") || !is("behavior", "allow") {
            return None;
        }
        let scope = match offer.get("destination")?.as_str()? {
            "session" => "in this session",
            "localSettings" => "in this project",
            // Kept in the repository, so it reaches whoever else uses it.
            "projectSettings" => "in this project, for everyone who works on it",
            "userSettings" => "in every project",
            _ => return None,
        };
        let rules = offer
            .get("rules")?
            .as_array()?
            .iter()
            .map(|rule| {
                let tool = rule.get("toolName")?.as_str()?;
                Some(match rule.get("ruleContent") {
                    None | Some(Value::Null) => format!("any {tool}"),
                    Some(content) => format!("{tool}({})", content.as_str()?),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let words = visible(&format!("{} {scope}", rules.join(", ")));
        let shown = !rules.is_empty() && words.chars().count() <= RULE_MAX;
        shown.then(|| (offer.clone(), words))
    })
}

/// The request in a hook's payload. `None` for the tools whose prompt is a
/// question or a plan rather than a yes or no: those stay in the terminal.
pub fn parse_request(
    body: &str,
    now: DateTime<Utc>,
) -> anyhow::Result<Option<(PermissionRequest, Option<Value>)>> {
    let input: HookInput = serde_json::from_str(body)?;
    if matches!(input.tool_name.as_str(), "AskUserQuestion" | "ExitPlanMode") {
        return Ok(None);
    }
    let detail = visible(&detail(&input.tool_name, &input.tool_input));
    let whole = detail.chars().count() <= DETAIL_MAX;
    let description = input
        .tool_input
        .get("description")
        .and_then(Value::as_str)
        .map(|text| visible(text).chars().take(200).collect());
    let (rule, always) = offered_rule(&input.permission_suggestions).unzip();
    let request = PermissionRequest {
        id: uuid::Uuid::new_v4().to_string(),
        provider: ProviderId::ClaudeCode,
        session_id: input.session_id,
        project: Path::new(&input.cwd)
            .file_name()
            .map(|name| visible(&name.to_string_lossy())),
        tool: visible(&input.tool_name),
        description,
        detail: if whole {
            detail
        } else {
            detail.chars().take(DETAIL_MAX).collect()
        },
        whole,
        always,
        requested_at: now,
    };
    Ok(Some((request, rule)))
}

/// Everything the tool was given, the part that matters most first.
fn detail(tool: &str, input: &Map<String, Value>) -> String {
    let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
    // Split on the newline alone, so that one missing at the end, or a
    // carriage return, still shows as a difference.
    let prefixed = |mark: &str, body: &str| {
        if body.is_empty() {
            return String::new();
        }
        body.split('\n')
            .map(|line| format!("{mark} {line}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (mut parts, shown): (Vec<String>, &[&str]) = match tool {
        "Bash" => (vec![text("command").to_string()], &["command"]),
        "Write" => (
            vec![
                text("file_path").to_string(),
                prefixed("+", text("content")),
            ],
            &["file_path", "content"],
        ),
        "Edit" => (
            vec![
                text("file_path").to_string(),
                prefixed("-", text("old_string")),
                prefixed("+", text("new_string")),
            ],
            &["file_path", "old_string", "new_string"],
        ),
        _ => (Vec::new(), &[]),
    };
    // The rest of the input too, so nothing it asks for goes unsaid. Only the
    // tools above have a `description` that is Claude's own note.
    let known = !shown.is_empty();
    for (key, value) in input {
        if (known && key == "description") || shown.contains(&key.as_str()) {
            continue;
        }
        parts.push(match value {
            Value::String(text) => format!("{key}: {text}"),
            other => format!("{key}: {other}"),
        });
    }
    parts.retain(|part| !part.is_empty());
    parts.join("\n")
}

/// Spells out characters that would hide or reorder what is really there.
fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let hidden = (c.is_control() && c != '\n' && c != '\t')
            || matches!(c,
                '\u{00AD}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
                | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
                | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}' | '\u{E0000}'..='\u{E0FFF}');
        if hidden {
            out.push_str(&format!("\\u{{{:04X}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// A Claude Code session as the registry last described it.
#[derive(Debug, Clone, Copy)]
pub struct Waiting {
    pub state: SessionKind,
    /// When that state began.
    pub since: DateTime<Utc>,
}

struct Pending {
    request: PermissionRequest,
    reply: oneshot::Sender<Answer>,
}

/// The requests waiting for an answer, oldest first.
#[derive(Default)]
pub struct Permissions {
    pending: Vec<Pending>,
}

impl Permissions {
    pub fn requests(&self) -> Vec<PermissionRequest> {
        self.pending.iter().map(|p| p.request.clone()).collect()
    }

    /// Holds a request; the receiver gets the answer, or an error once it is
    /// withdrawn. `None` when too many are held already.
    pub fn hold(&mut self, request: PermissionRequest) -> Option<oneshot::Receiver<Answer>> {
        if self.pending.len() >= PENDING_MAX {
            return None;
        }
        let (reply, answer) = oneshot::channel();
        self.pending.push(Pending { request, reply });
        Some(answer)
    }

    /// Answers a request; false when it is gone, or when allowing one that
    /// was not shown whole.
    pub fn answer(&mut self, id: &str, answer: Answer) -> bool {
        let Some(at) = self.pending.iter().position(|p| p.request.id == id) else {
            return false;
        };
        let request = &self.pending[at].request;
        let shown = match answer {
            Answer::Deny => true,
            Answer::Allow => request.whole,
            Answer::Always => request.whole && request.always.is_some(),
        };
        if !shown {
            return false;
        }
        self.pending.remove(at).reply.send(answer).is_ok()
    }

    pub fn withdraw(&mut self, id: &str) -> bool {
        let before = self.pending.len();
        self.pending.retain(|p| p.request.id != id);
        self.pending.len() != before
    }

    /// Drops the requests whose session went on without them. `sessions` is
    /// the registry, by session id; a session it does not list has ended.
    pub fn settle(&mut self, sessions: &HashMap<String, Waiting>, now: DateTime<Utc>) -> bool {
        let lag = Duration::seconds(REGISTRY_LAG_SECS);
        let before = self.pending.len();
        self.pending.retain(|p| {
            let asked = p.request.requested_at;
            if now - asked < lag {
                return true;
            }
            sessions
                .get(&p.request.session_id)
                // A wait that began well after the request is about another.
                .is_some_and(|s| s.state == SessionKind::WaitingYou && s.since <= asked + lag)
        });
        self.pending.len() != before
    }
}

/// Ours whatever its key: an old one is replaced, not left beside the new.
fn is_ours(hook: &Value) -> bool {
    hook.get("url")
        .and_then(Value::as_str)
        .is_some_and(|url| url.split('?').next() == Some(hook_base().as_str()))
}

fn read_settings(path: &Path) -> anyhow::Result<Map<String, Value>> {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // A link to nowhere: writing would put a file in its place.
            anyhow::ensure!(
                !path.is_symlink(),
                "Claude Code's settings.json is a link to a file that is not there"
            );
            return Ok(Map::new());
        }
        Err(err) => return Err(err).context("could not read Claude Code's settings"),
    };
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    serde_json::from_str(&raw).context("Claude Code's settings.json is not a valid JSON object")
}

fn our_hooks(settings: &Map<String, Value>) -> impl Iterator<Item = &Value> {
    settings
        .get("hooks")
        .and_then(|hooks| hooks.get(EVENT))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|group| group.get("hooks").and_then(Value::as_array))
        .flatten()
        .filter(|hook| is_ours(hook))
}

/// Whether Claude Code's settings send permission requests to `url`.
pub fn hook_installed(path: &Path, url: &str) -> bool {
    read_settings(path).is_ok_and(|settings| {
        let found = our_hooks(&settings).any(|h| h.get("url").and_then(Value::as_str) == Some(url));
        found
    })
}

/// Adds the hook to Claude Code's settings, or takes it out, leaving
/// everything else in the file as it was.
pub fn set_hook(path: &Path, url: &str, on: bool) -> anyhow::Result<()> {
    let mut settings = read_settings(path)?;
    if on && hook_installed(path, url) {
        return Ok(());
    }
    if our_hooks(&settings).next().is_some() {
        remove_ours(&mut settings);
    } else if !on {
        return Ok(());
    }
    if on {
        let shape =
            || anyhow::anyhow!("the hooks in Claude Code's settings are not in a known shape");
        let groups = settings
            .entry("hooks")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(shape)?
            .entry(EVENT)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(shape)?;
        groups.push(json!({
            "hooks": [{ "type": "http", "url": url, "timeout": HOOK_TIMEOUT }]
        }));
    }
    write_settings(path, &settings)
}

fn remove_ours(settings: &mut Map<String, Value>) {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(groups) = hooks.get_mut(EVENT).and_then(Value::as_array_mut) else {
        return;
    };
    // Only groups emptied by this go; the user's own stay, even empty.
    groups.retain_mut(|group| {
        let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
            return true;
        };
        let before = list.len();
        list.retain(|hook| !is_ours(hook));
        list.len() == before || !list.is_empty()
    });
    if groups.is_empty() {
        hooks.shift_remove(EVENT);
    }
    if hooks.is_empty() {
        settings.shift_remove("hooks");
    }
}

/// Written beside the file, then moved over it, so Claude Code never reads
/// half of it. A link keeps being one: its target is what is replaced.
fn write_settings(path: &Path, settings: &Map<String, Value>) -> anyhow::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mode = std::fs::metadata(&target).map_or(0o600, |meta| meta.permissions().mode() & 0o777);
    let tmp = target.with_extension(format!("json.omega-{}", uuid::Uuid::new_v4().simple()));
    let mut raw = serde_json::to_string_pretty(settings)?;
    raw.push('\n');
    // The name is this call's own, so removing it below is safe.
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&tmp)
        .and_then(|mut file| {
            file.write_all(raw.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, &target));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written.context("could not write Claude Code's settings")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(tool: &str, input: Value) -> PermissionRequest {
        let body = json!({
            "session_id": "s1", "cwd": "/home/me/app", "hook_event_name": EVENT,
            "tool_name": tool, "tool_input": input,
        });
        parse_request(&body.to_string(), Utc::now())
            .unwrap()
            .unwrap()
            .0
    }

    #[test]
    fn a_command_is_shown_whole_with_every_option() {
        let r = request(
            "Bash",
            json!({ "command": "rm -rf build\nmake", "description": "Rebuild",
                    "dangerouslyDisableSandbox": true }),
        );
        assert_eq!(
            r.detail,
            "rm -rf build\nmake\ndangerouslyDisableSandbox: true"
        );
        assert_eq!(r.description.as_deref(), Some("Rebuild"));
        assert_eq!(r.project.as_deref(), Some("app"));
        assert!(r.whole);
    }

    #[test]
    fn an_edit_reads_as_a_diff_and_other_tools_list_their_input() {
        let r = request(
            "Edit",
            json!({ "file_path": "/a.rs", "old_string": "x\ny", "new_string": "z" }),
        );
        assert_eq!(r.detail, "/a.rs\n- x\n- y\n+ z");
        let r = request(
            "mcp__mail__send",
            json!({ "to": "a@b.c", "description": "hi" }),
        );
        assert_eq!(r.detail, "to: a@b.c\ndescription: hi");
    }

    #[test]
    fn line_endings_show_in_an_edit() {
        let edit = |old: &str, new: &str| {
            request(
                "Edit",
                json!({ "file_path": "/a", "old_string": old, "new_string": new }),
            )
            .detail
        };
        assert_eq!(edit("x\n", "x"), "/a\n- x\n- \n+ x");
        assert_eq!(edit("x\r\ny", "x\ny"), "/a\n- x\\u{000D}\n- y\n+ x\n+ y");
        assert_eq!(edit("x", ""), "/a\n- x");
    }

    #[test]
    fn the_key_is_made_once_and_private() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("omega-key-{}", uuid::Uuid::new_v4()));
        let key = hook_key(&path).unwrap();
        assert_eq!(key.len(), 32);
        assert_eq!(hook_key(&path).unwrap(), key);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn only_a_rule_can_be_kept_and_it_says_what_it_grants() {
        let rule = json!({ "type": "addRules", "behavior": "allow", "destination": "localSettings",
            "rules": [{ "toolName": "Bash", "ruleContent": "npm test:*" }] });
        let mode = json!({ "type": "setMode", "mode": "acceptEdits", "destination": "session" });
        let (kept, words) = offered_rule(&[mode.clone(), rule.clone()]).unwrap();
        assert_eq!(words, "Bash(npm test:*) in this project");
        assert_eq!(
            Answer::Always.to_hook_output(Some(kept))["hookSpecificOutput"]["decision"],
            json!({ "behavior": "allow", "updatedPermissions": [rule] })
        );
        assert!(offered_rule(&[mode]).is_none());

        let mut any = rule.clone();
        any["rules"] = json!([{ "toolName": "WebSearch" }]);
        any["destination"] = json!("session");
        assert_eq!(
            offered_rule(&[any]).unwrap().1,
            "any WebSearch in this session"
        );
        let mut shared = rule.clone();
        shared["destination"] = json!("projectSettings");
        assert!(offered_rule(&[shared])
            .unwrap()
            .1
            .ends_with("for everyone who works on it"));
        let mut long = rule.clone();
        long["rules"][0]["ruleContent"] = json!("x".repeat(RULE_MAX));
        assert!(offered_rule(&[long]).is_none());
        let mut deny = rule;
        deny["behavior"] = json!("deny");
        assert!(offered_rule(&[deny]).is_none());

        // Without a rule on screen there is nothing to keep.
        let r = request("Bash", json!({ "command": "ls" }));
        let id = r.id.clone();
        let mut held = Permissions::default();
        let _answer = held.hold(r);
        assert!(!held.answer(&id, Answer::Always));
        assert!(held.answer(&id, Answer::Allow));
    }

    #[test]
    fn hidden_characters_are_spelled_out() {
        let r = request(
            "Bash",
            json!({ "command": "ls \u{202E}x\u{200B}\r\u{1b}[2K" }),
        );
        assert_eq!(r.detail, "ls \\u{202E}x\\u{200B}\\u{000D}\\u{001B}[2K");
    }

    #[test]
    fn questions_and_plans_stay_in_the_terminal() {
        let body = json!({ "session_id": "s", "tool_name": "AskUserQuestion", "tool_input": {} });
        assert!(parse_request(&body.to_string(), Utc::now())
            .unwrap()
            .is_none());
    }

    #[test]
    fn a_request_not_shown_whole_can_be_denied_but_not_allowed() {
        let r = request("Bash", json!({ "command": "x".repeat(DETAIL_MAX + 1) }));
        assert!(!r.whole);
        let id = r.id.clone();
        let mut held = Permissions::default();
        let mut answer = held.hold(r).unwrap();
        assert!(!held.answer(&id, Answer::Allow));
        assert!(answer.try_recv().is_err());
        assert!(held.answer(&id, Answer::Deny));
        assert_eq!(answer.try_recv(), Ok(Answer::Deny));
        assert!(!held.answer(&id, Answer::Deny));
    }

    #[test]
    fn a_request_goes_once_its_session_moves_on() {
        let now = Utc::now();
        let ago = |secs| now - Duration::seconds(secs);
        let holds = |state, since, asked| {
            let mut r = request("Bash", json!({ "command": "ls" }));
            r.requested_at = asked;
            let mut held = Permissions::default();
            let _answer = held.hold(r);
            let sessions = HashMap::from([("s1".to_string(), Waiting { state, since })]);
            held.settle(&sessions, now);
            !held.requests().is_empty()
        };
        assert!(holds(SessionKind::WaitingYou, ago(10), ago(10)));
        // The registry has not caught up yet.
        assert!(holds(SessionKind::Busy, ago(30), ago(1)));
        // Answered in the terminal.
        assert!(!holds(SessionKind::Busy, ago(2), ago(10)));
        // Waiting again, for something later.
        assert!(!holds(SessionKind::WaitingYou, ago(2), ago(60)));
        // The session ended.
        let mut held = Permissions::default();
        let mut r = request("Bash", json!({ "command": "ls" }));
        r.requested_at = ago(10);
        let mut answer = held.hold(r).unwrap();
        assert!(held.settle(&HashMap::new(), now));
        assert!(answer.try_recv().is_err());
    }

    #[test]
    fn the_hook_comes_and_goes_without_touching_the_rest() {
        let dir = std::env::temp_dir().join(format!("omega-hook-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let url = hook_url("one");
        let original = serde_json::to_string_pretty(&json!({
            "zeta": 1,
            "hooks": {
                "Stop": [{ "hooks": [{ "type": "command", "command": "beep" }] }],
                "PermissionRequest": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": "log" }] }]
            },
            "alpha": { "b": 2, "a": 1 }
        }))
        .unwrap()
            + "\n";
        std::fs::write(&path, &original).unwrap();

        set_hook(&path, &url, true).unwrap();
        assert!(hook_installed(&path, &url));
        set_hook(&path, &url, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path)
                .unwrap()
                .matches(&hook_base())
                .count(),
            1
        );
        // Another key takes the old one's place.
        let other = hook_url("two");
        assert!(!hook_installed(&path, &other));
        set_hook(&path, &other, true).unwrap();
        assert!(hook_installed(&path, &other) && !hook_installed(&path, &url));
        set_hook(&path, &url, false).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        // A file it cannot read is left alone.
        std::fs::write(&path, "{ // mine\n}").unwrap();
        assert!(set_hook(&path, &url, true).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ // mine\n}");

        // Nor is a link to nowhere replaced.
        let link = dir.join("link.json");
        std::os::unix::fs::symlink(dir.join("gone.json"), &link).unwrap();
        assert!(set_hook(&link, &url, true).is_err());
        assert!(link.is_symlink());

        // From nothing, and back to an empty object.
        std::fs::remove_file(&path).unwrap();
        set_hook(&path, &url, true).unwrap();
        set_hook(&path, &url, false).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
