use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime};

use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as AsyncBufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::time::timeout;

use crate::codex_profile::CodexProfile;
use crate::models::{CodexAccountInfo, QuotaWindow, ToolKind};
use crate::paths::{codex_root_dir, find_codex_executable};

const APP_SERVER_TIMEOUT: Duration = Duration::from_secs(15);
const EXIT_TIMEOUT: Duration = Duration::from_secs(3);
const FIVE_HOUR_DURATION_MINS: i64 = 300;
const SEVEN_DAY_DURATION_MINS: i64 = 10_080;
const MONTHLY_MIN_MINS: i64 = 28 * 24 * 60;
const MONTHLY_MAX_MINS: i64 = 31 * 24 * 60;

#[derive(Debug, Clone, PartialEq)]
pub struct AppServerAccountInfo {
    pub r#type: String,
    pub plan_type: Option<String>,
    pub email_present: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RateWindow {
    pub used_percent: f64,
    pub window_duration_mins: Option<i64>,
    pub resets_at: Option<DateTime<Utc>>,
}

impl RateWindow {
    pub fn remaining_percent(&self) -> f64 {
        (100.0 - self.used_percent).clamp(0.0, 100.0)
    }
}

/// Official rate-limit data read from the local Codex app-server
/// (adapted from shanggqm/codexU codex_app_server.rs, MIT).
#[derive(Debug, Clone, PartialEq)]
pub struct CodexAppServerQuotaSnapshot {
    pub account: Option<AppServerAccountInfo>,
    pub limit_id: Option<String>,
    pub limit_name: Option<String>,
    pub quota_read_succeeded: bool,
    pub five_hour_quota: Option<RateWindow>,
    pub seven_day_quota: Option<RateWindow>,
    pub monthly_quota: Option<RateWindow>,
}

impl CodexAppServerQuotaSnapshot {
    pub fn unavailable() -> Self {
        Self {
            account: None,
            limit_id: None,
            limit_name: None,
            quota_read_succeeded: false,
            five_hour_quota: None,
            seven_day_quota: None,
            monthly_quota: None,
        }
    }

    pub fn from_rate_limit_response(response: &Value) -> Self {
        let Some(limits) = selected_rate_limits(response) else {
            return Self::unavailable();
        };

        let raw_windows = [limits.get("primary"), limits.get("secondary")];
        let has_window_fields = raw_windows.iter().any(|w| w.is_some());
        let parsed_windows = raw_windows.map(|w| w.and_then(parse_rate_window));
        let has_malformed_window = raw_windows
            .iter()
            .zip(parsed_windows.iter())
            .any(|(raw, parsed)| matches!(raw, Some(v) if !v.is_null()) && parsed.is_none());

        let available: Vec<RateWindow> = parsed_windows.into_iter().flatten().collect();
        let five_hour: Vec<_> = available
            .iter()
            .filter(|w| w.window_duration_mins == Some(FIVE_HOUR_DURATION_MINS))
            .cloned()
            .collect();
        let seven_day: Vec<_> = available
            .iter()
            .filter(|w| w.window_duration_mins == Some(SEVEN_DAY_DURATION_MINS))
            .cloned()
            .collect();
        let monthly: Vec<_> = available
            .iter()
            .filter(|w| is_monthly_duration(w.window_duration_mins))
            .cloned()
            .collect();
        let has_unclassified = available.iter().any(|w| {
            !matches!(
                w.window_duration_mins,
                Some(FIVE_HOUR_DURATION_MINS | SEVEN_DAY_DURATION_MINS)
            ) && !is_monthly_duration(w.window_duration_mins)
        });

        let ok = has_window_fields
            && !has_malformed_window
            && five_hour.len() <= 1
            && seven_day.len() <= 1
            && monthly.len() <= 1
            && !has_unclassified;
        if !ok {
            return Self::unavailable();
        }

        Self {
            account: None,
            limit_id: limits
                .get("limitId")
                .and_then(Value::as_str)
                .map(str::to_owned),
            limit_name: limits
                .get("limitName")
                .and_then(Value::as_str)
                .map(str::to_owned),
            quota_read_succeeded: true,
            five_hour_quota: single_window(five_hour),
            seven_day_quota: single_window(seven_day),
            monthly_quota: single_window(monthly),
        }
    }
}

#[allow(async_fn_in_trait)]
pub trait AppServerTransport {
    async fn request(&mut self, request: Value) -> anyhow::Result<Value>;
    async fn notify(&mut self, notification: Value) -> anyhow::Result<()>;
}

async fn read_quota_from_transport<T: AppServerTransport>(
    transport: &mut T,
) -> anyhow::Result<CodexAppServerQuotaSnapshot> {
    request_result(
        transport,
        serde_json::json!({
            "id": 1,
            "method": "initialize",
            "params": {
                "clientInfo": {
                    "name": "duet",
                    "title": "Duet",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "capabilities": {
                    "experimentalApi": true,
                    "optOutNotificationMethods": []
                }
            }
        }),
    )
    .await?;
    transport
        .notify(serde_json::json!({ "method": "initialized" }))
        .await?;

    let account_result = request_result(
        transport,
        serde_json::json!({
            "id": 2,
            "method": "account/read",
            "params": { "refreshToken": false }
        }),
    )
    .await?;
    let rate_limits_result = request_result(
        transport,
        serde_json::json!({ "id": 3, "method": "account/rateLimits/read" }),
    )
    .await?;

    let mut quota = CodexAppServerQuotaSnapshot::from_rate_limit_response(&rate_limits_result);
    quota.account = parse_app_server_account(&account_result);
    Ok(quota)
}

async fn request_result<T: AppServerTransport>(
    transport: &mut T,
    request: Value,
) -> anyhow::Result<Value> {
    let response = transport.request(request).await?;
    if let Some(error) = response.get("error") {
        if crate::quota_sync::is_throttled(&error.to_string()) {
            return Err(crate::quota_sync::limited_error(&error.to_string()));
        }
        if error.to_string().contains("401") || error.to_string().contains("403") {
            anyhow::bail!("Codex 登录受限 (403)");
        }
        anyhow::bail!("Codex app-server rejected a read-only quota request")
    }
    response
        .get("result")
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("Codex app-server returned no result for a quota request"))
}

fn parse_app_server_account(value: &Value) -> Option<AppServerAccountInfo> {
    let account = value.get("account")?;
    Some(AppServerAccountInfo {
        r#type: account.get("type")?.as_str()?.to_owned(),
        plan_type: account
            .get("planType")
            .and_then(Value::as_str)
            .map(str::to_owned),
        email_present: account.get("email").is_some_and(|email| !email.is_null()),
    })
}

fn has_rate_window(limits: &Value) -> bool {
    limits.is_object()
        && ["primary", "secondary"]
            .into_iter()
            .any(|key| limits.get(key).is_some_and(Value::is_object))
}

fn selected_rate_limits(response: &Value) -> Option<&Value> {
    response
        .get("rateLimitsByLimitId")
        .and_then(|buckets| buckets.get("codex"))
        .filter(|value| has_rate_window(value))
        .or_else(|| response.get("rateLimits").filter(|value| value.is_object()))
}

fn parse_rate_window(value: &Value) -> Option<RateWindow> {
    let used_percent = value.get("usedPercent")?.as_f64()?;
    let resets_at = value
        .get("resetsAt")
        .and_then(Value::as_i64)
        .and_then(|seconds| Utc.timestamp_opt(seconds, 0).single());
    Some(RateWindow {
        used_percent,
        window_duration_mins: value.get("windowDurationMins").and_then(Value::as_i64),
        resets_at,
    })
}

fn is_monthly_duration(duration_mins: Option<i64>) -> bool {
    matches!(duration_mins, Some(d) if (MONTHLY_MIN_MINS..=MONTHLY_MAX_MINS).contains(&d))
}

fn single_window(mut matches: Vec<RateWindow>) -> Option<RateWindow> {
    (matches.len() == 1).then(|| matches.remove(0))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CodexQuotaResult {
    pub windows: Vec<QuotaWindow>,
    pub account: Option<CodexAccountInfo>,
}

struct PipeAppServerTransport {
    stdin: ChildStdin,
    stdout: Lines<AsyncBufReader<ChildStdout>>,
}

#[allow(async_fn_in_trait)]
impl AppServerTransport for PipeAppServerTransport {
    async fn request(&mut self, request: Value) -> anyhow::Result<Value> {
        let request_id = request
            .get("id")
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("App-server request missing id"))?;
        self.notify(request).await?;

        while let Some(line) = self.stdout.next_line().await? {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(response) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if response.get("id") == Some(&request_id) {
                return Ok(response);
            }
        }
        anyhow::bail!("Codex app-server closed stdout before replying")
    }

    async fn notify(&mut self, notification: Value) -> anyhow::Result<()> {
        self.stdin
            .write_all(format!("{notification}\n").as_bytes())
            .await?;
        self.stdin.flush().await?;
        Ok(())
    }
}

pub async fn fetch_codex_quota() -> anyhow::Result<Vec<QuotaWindow>> {
    Ok(fetch_codex_quota_with_account().await?.windows)
}

pub async fn fetch_codex_quota_with_account() -> anyhow::Result<CodexQuotaResult> {
    let codex_root = codex_root_dir();
    match fetch_via_app_server(&codex_root, false)
        .await
        .map(|(quota, _)| quota)
    {
        Ok(res) if !res.windows.is_empty() => return Ok(res),
        Ok(res) => {
            tracing::warn!("Codex app-server returned no quota windows; falling back to rollout");
            let fallback = tokio::task::spawn_blocking(move || {
                read_rollout_fallback_with_account(&codex_root)
            })
            .await??;
            return Ok(CodexQuotaResult {
                windows: fallback.windows,
                account: merge_codex_accounts(res.account, fallback.account),
            });
        }
        Err(err) => {
            tracing::warn!("Codex app-server quota read failed ({err}); falling back to rollout");
        }
    }

    let codex_root = codex_root_dir();
    tokio::task::spawn_blocking(move || read_rollout_fallback_with_account(&codex_root)).await?
}

async fn read_profile<T: AppServerTransport>(transport: &mut T) -> anyhow::Result<CodexProfile> {
    let result = request_result(
        transport,
        serde_json::json!({
            "id": 4, "method": "account/usage/read"
        }),
    )
    .await?;
    CodexProfile::parse(result, Utc::now())
}

pub(crate) async fn fetch_via_app_server(
    codex_root: &Path,
    want_profile: bool,
) -> anyhow::Result<(CodexQuotaResult, Option<anyhow::Result<CodexProfile>>)> {
    let local_account = read_codex_local_account(codex_root);
    let executable = find_codex_executable()
        .ok_or_else(|| anyhow::anyhow!("Could not find codex CLI executable"))?;
    let mut command = Command::new(executable);
    command
        .args(["app-server", "--disable", "plugins", "--listen", "stdio://"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command.spawn()?;
    let mut transport = PipeAppServerTransport {
        stdin: child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("Missing app-server stdin"))?,
        stdout: AsyncBufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| anyhow::anyhow!("Missing app-server stdout"))?,
        )
        .lines(),
    };
    let result = timeout(
        APP_SERVER_TIMEOUT,
        read_quota_from_transport(&mut transport),
    )
    .await
    .map_err(|_| anyhow::anyhow!("Timed out reading Codex app-server quota"))?;
    let quota_at = Utc::now();
    let profile = if want_profile && result.is_ok() {
        Some(
            timeout(Duration::from_secs(8), read_profile(&mut transport))
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Codex profile timeout"))),
        )
    } else {
        None
    };
    drop(transport);
    let _ = timeout(EXIT_TIMEOUT, child.wait()).await;
    let snapshot = result?;
    let app_account = codex_account_from_snapshot(&snapshot);
    if !snapshot.quota_read_succeeded {
        anyhow::bail!("Codex app-server returned empty quota snapshot");
    }
    Ok((
        CodexQuotaResult {
            windows: windows_from_app_server_snapshot(&snapshot, quota_at),
            account: merge_codex_accounts(app_account, local_account),
        },
        profile,
    ))
}

fn codex_account_from_snapshot(snapshot: &CodexAppServerQuotaSnapshot) -> Option<CodexAccountInfo> {
    let acc = snapshot.account.as_ref()?;
    let plan_type = normalize_plan_type(acc.plan_type.as_deref());
    let auth_type = normalize_non_empty(Some(acc.r#type.as_str()));
    if plan_type.is_none() && auth_type.is_none() {
        return None;
    }
    Some(CodexAccountInfo {
        plan_type,
        auth_type,
        email: None,
        source: Some("app-server".to_string()),
    })
}

pub fn merge_codex_accounts(
    primary: Option<CodexAccountInfo>,
    fallback: Option<CodexAccountInfo>,
) -> Option<CodexAccountInfo> {
    match (primary, fallback) {
        (None, None) => None,
        (Some(p), None) => (!is_account_empty(&p)).then_some(p),
        (None, Some(f)) => (!is_account_empty(&f)).then_some(f),
        (Some(p), Some(f)) => {
            let merged = CodexAccountInfo {
                plan_type: p.plan_type.or(f.plan_type),
                auth_type: p.auth_type.or(f.auth_type),
                email: p.email.or(f.email),
                source: p.source.or(f.source),
            };
            (!is_account_empty(&merged)).then_some(merged)
        }
    }
}

fn is_account_empty(acc: &CodexAccountInfo) -> bool {
    acc.plan_type.is_none() && acc.auth_type.is_none() && acc.email.is_none()
}

fn normalize_non_empty(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn normalize_plan_type(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
}

pub fn read_codex_local_account(codex_root: &Path) -> Option<CodexAccountInfo> {
    read_codex_identity(codex_root).map(|(account, _)| account)
}

/// The cache key must distinguish both users sharing a workspace and a user
/// switching workspaces. Never persist the raw ID token or workspace ID.
pub(crate) fn read_codex_identity(codex_root: &Path) -> Option<(CodexAccountInfo, Option<String>)> {
    use sha2::{Digest, Sha256};
    let raw = std::fs::read_to_string(codex_root.join("auth.json")).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let auth_mode = normalize_non_empty(val.get("auth_mode").and_then(Value::as_str));
    let id_token = val
        .get("tokens")
        .and_then(|t| t.get("id_token"))
        .and_then(Value::as_str);

    let mut plan_type: Option<String> = None;
    let mut email: Option<String> = None;

    if let Some(jwt) = id_token {
        if let Some(payload_b64) = jwt.split('.').nth(1) {
            if let Some(bytes) = decode_base64url(payload_b64) {
                if let Ok(claims) = serde_json::from_slice::<Value>(&bytes) {
                    plan_type = normalize_plan_type(
                        claims
                            .get("https://api.openai.com/auth")
                            .and_then(|a| a.get("chatgpt_plan_type"))
                            .and_then(Value::as_str),
                    );
                    email = normalize_non_empty(claims.get("email").and_then(Value::as_str));
                }
            }
        }
    }

    let has_api_key = val
        .get("OPENAI_API_KEY")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    if plan_type.is_none()
        && (auth_mode.as_deref() == Some("api_key") || (has_api_key && id_token.is_none()))
    {
        plan_type = Some("api".to_string());
    }

    let info = CodexAccountInfo {
        plan_type,
        auth_type: auth_mode,
        email,
        source: Some("auth-json".to_string()),
    };
    let scope = info
        .email
        .as_deref()
        .zip(val.pointer("/tokens/account_id").and_then(Value::as_str))
        .filter(|(_, id)| !id.trim().is_empty() && id_token.is_some())
        .map(|(email, id)| {
            format!(
                "{:x}",
                Sha256::digest(format!("{}\0{}", email.to_lowercase(), id))
            )
        });
    (!is_account_empty(&info)).then_some((info, scope))
}

fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

pub fn windows_from_app_server_snapshot(
    snapshot: &CodexAppServerQuotaSnapshot,
    fetched_at: DateTime<Utc>,
) -> Vec<QuotaWindow> {
    let mut windows = Vec::new();
    let group = snapshot
        .limit_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("Codex")
        .to_string();

    if let Some(five_h) = &snapshot.five_hour_quota {
        windows.push(QuotaWindow {
            tool: ToolKind::Codex,
            group: group.clone(),
            window: "5h".to_string(),
            remaining_percent: five_h.remaining_percent(),
            used_percent: five_h.used_percent.clamp(0.0, 100.0),
            resets_at: five_h.resets_at,
            source: "app-server".to_string(),
            fetched_at,
        });
    }
    if let Some(weekly) = &snapshot.seven_day_quota {
        windows.push(QuotaWindow {
            tool: ToolKind::Codex,
            group: group.clone(),
            window: "weekly".to_string(),
            remaining_percent: weekly.remaining_percent(),
            used_percent: weekly.used_percent.clamp(0.0, 100.0),
            resets_at: weekly.resets_at,
            source: "app-server".to_string(),
            fetched_at,
        });
    }
    if let Some(monthly) = &snapshot.monthly_quota {
        windows.push(QuotaWindow {
            tool: ToolKind::Codex,
            group,
            window: "monthly".to_string(),
            remaining_percent: monthly.remaining_percent(),
            used_percent: monthly.used_percent.clamp(0.0, 100.0),
            resets_at: monthly.resets_at,
            source: "app-server".to_string(),
            fetched_at,
        });
    }
    windows
}

pub fn read_rollout_fallback(codex_root: &Path) -> anyhow::Result<Vec<QuotaWindow>> {
    Ok(read_rollout_fallback_with_account(codex_root)?.windows)
}

/// The desktop writes provider-reported limits in its existing token_count events.
/// A file can be hundreds of MB and a copied/forked file can have a new mtime but
/// old events. Use mtime only to narrow the search, never as the quota timestamp.
pub fn latest_local_quota(
    codex_root: &Path,
    since: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    local: Option<&CodexAccountInfo>,
) -> Option<CodexQuotaResult> {
    let auth_changed = std::fs::metadata(codex_root.join("auth.json"))
        .and_then(|m| m.modified())
        .ok()
        .map(DateTime::<Utc>::from);
    let mut best = since
        .max(auth_changed)
        .max(Some(now - chrono::Duration::hours(24)));
    let mut files = Vec::new();
    collect_rollout_files(&codex_root.join("sessions"), &mut files);
    files.sort_unstable_by_key(|(stamp, _)| std::cmp::Reverse(*stamp));
    let mut result = None;
    for (modified, path) in files.into_iter().take(20) {
        if best
            .is_some_and(|ts| DateTime::<Utc>::from(modified) + chrono::Duration::seconds(2) < ts)
        {
            break;
        }
        let Ok(mut file) = File::open(path) else {
            continue;
        };
        let Ok(meta) = file.metadata() else { continue };
        let offset = meta.len().saturating_sub(1024 * 1024);
        if file.seek(SeekFrom::Start(offset)).is_err() {
            continue;
        }
        let mut tail = Vec::new();
        if file.take(1024 * 1024).read_to_end(&mut tail).is_err() {
            continue;
        }
        let mut lines = tail.split(|&b| b == b'\n');
        if offset != 0 {
            lines.next();
        }
        for line in lines.rev() {
            if !line.starts_with(b"{") || memchr::memmem::find(line, b"\"rate_limits\"").is_none() {
                continue;
            }
            let Ok(event) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            let payload = &event["payload"];
            if event["type"] != "event_msg" || payload["type"] != "token_count" {
                continue;
            }
            let Some(at) = event["timestamp"]
                .as_str()
                .and_then(|ts| ts.parse::<DateTime<Utc>>().ok())
            else {
                continue;
            };
            if at > now || best.is_some_and(|prev| at <= prev) {
                continue;
            }
            let limits = &payload["rate_limits"];
            if !matches!(limits["limit_id"].as_str(), None | Some("" | "codex")) {
                continue;
            }
            let plan = normalize_plan_type(limits["plan_type"].as_str());
            if matches!((local.and_then(|a| a.plan_type.as_ref()), &plan),
                (Some(a), Some(b)) if !a.eq_ignore_ascii_case(b))
            {
                continue;
            }
            let mut windows = parse_rate_limits_object(limits, at);
            if windows.is_empty()
                || windows.iter().any(|q| {
                    !matches!(q.window.as_str(), "5h" | "weekly" | "monthly")
                        || q.resets_at.is_some_and(|time| time <= now)
                })
            {
                continue;
            }
            for window in &mut windows {
                window.source = "codex-session".into();
            }
            let account = plan.map(|plan| CodexAccountInfo {
                plan_type: Some(plan),
                auth_type: Some("chatgpt".into()),
                email: None,
                source: Some("codex-session".into()),
            });
            result = Some(CodexQuotaResult {
                windows,
                account: merge_codex_accounts(local.cloned(), account),
            });
            best = Some(at);
            break;
        }
    }
    result
}

pub fn read_rollout_fallback_with_account(codex_root: &Path) -> anyhow::Result<CodexQuotaResult> {
    let local = read_codex_local_account(codex_root);
    latest_local_quota(codex_root, None, Utc::now(), local.as_ref())
        .ok_or_else(|| anyhow::anyhow!("No recent Codex account limits found in local sessions"))
}

fn collect_rollout_files(dir: &Path, out: &mut Vec<(SystemTime, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            collect_rollout_files(&path, out);
        } else if kind.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("rollout-") && n.ends_with(".jsonl"))
        {
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            out.push((mtime, path));
        }
    }
}

pub fn parse_rollout_file_rate_limits(
    path: &Path,
    fetched_at: DateTime<Utc>,
) -> anyhow::Result<Option<Vec<QuotaWindow>>> {
    Ok(parse_rollout_file_rate_limits_with_account(path, fetched_at)?.map(|r| r.windows))
}

pub fn parse_rollout_file_rate_limits_with_account(
    path: &Path,
    fetched_at: DateTime<Utc>,
) -> anyhow::Result<Option<CodexQuotaResult>> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut latest_codex: Option<Value> = None;
    let mut latest_any: Option<Value> = None;

    for line in reader.lines() {
        let line = line?;
        if !line.contains("\"rate_limits\"") {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let payload = val.get("payload").unwrap_or(&val);
        if payload.get("type").and_then(Value::as_str) == Some("token_count")
            && payload.get("rate_limits").is_some_and(Value::is_object)
        {
            let rl = &payload["rate_limits"];
            let is_codex = rl
                .get("limit_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .is_none_or(|id| id.is_empty() || id == "codex");
            if is_codex {
                latest_codex = Some(rl.clone());
            } else {
                latest_any = Some(rl.clone());
            }
        }
    }

    Ok(latest_codex.or(latest_any).map(|rl| {
        let plan_type = normalize_plan_type(rl.get("plan_type").and_then(Value::as_str));
        let account = plan_type.map(|pt| CodexAccountInfo {
            plan_type: Some(pt),
            auth_type: Some("chatgpt".to_string()),
            email: None,
            source: Some("rollout".to_string()),
        });
        CodexQuotaResult {
            windows: parse_rate_limits_object(&rl, fetched_at),
            account,
        }
    }))
}

fn parse_rate_limits_object(rl: &Value, fetched_at: DateTime<Utc>) -> Vec<QuotaWindow> {
    let group = rl
        .get("limit_name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("Codex")
        .to_string();
    let mut windows = Vec::new();
    for key in ["primary", "secondary"] {
        let Some(bucket) = rl.get(key).filter(|v| v.is_object()) else {
            continue;
        };
        let Some(used) = bucket.get("used_percent").and_then(Value::as_f64) else {
            continue;
        };
        if !(0.0..=100.0).contains(&used) {
            continue;
        }
        let remaining = (100.0 - used).clamp(0.0, 100.0);
        let mins = bucket.get("window_minutes").and_then(Value::as_i64);
        let window = match mins {
            Some(300) => "5h".to_string(),
            Some(10080) => "weekly".to_string(),
            Some(m) if (MONTHLY_MIN_MINS..=MONTHLY_MAX_MINS).contains(&m) => "monthly".to_string(),
            Some(m) => format!("{m}m"),
            None if key == "primary" => "5h".to_string(),
            None => "weekly".to_string(),
        };
        let resets_at = bucket
            .get("resets_at")
            .and_then(Value::as_i64)
            .and_then(|secs| Utc.timestamp_opt(secs, 0).single());

        windows.push(QuotaWindow {
            tool: ToolKind::Codex,
            group: group.clone(),
            window,
            remaining_percent: remaining,
            used_percent: used,
            resets_at,
            source: "rollout-fallback".to_string(),
            fetched_at,
        });
    }
    windows
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[tokio::test]
    async fn profile_uses_account_scope_and_ignores_thread_usage() {
        struct Mock;
        impl AppServerTransport for Mock {
            async fn request(&mut self, request: Value) -> anyhow::Result<Value> {
                assert_eq!(request, json!({"id":4,"method":"account/usage/read"}));
                Ok(json!({"id":4,"result":{
                    "dailyUsageBuckets":[{"startDate":"2026-12-17","tokens":38516982}],
                    "summary":{"currentStreakDays":8,"longestStreakDays":71},
                    "threadUsage":null
                }}))
            }
            async fn notify(&mut self, _: Value) -> anyhow::Result<()> {
                unreachable!()
            }
        }
        let profile = read_profile(&mut Mock).await.unwrap();
        assert_eq!(profile.days["2026-12-17"], 38_516_982);
        assert_eq!(profile.summary.longest_streak_days, Some(71));
    }

    #[test]
    fn converts_app_server_snapshot() {
        let resp = json!({
            "rateLimits": {
                "limitId": "codex",
                "limitName": null,
                "primary": {"usedPercent": 6, "windowDurationMins": 300, "resetsAt": 1796112555},
                "secondary": {"usedPercent": 2, "windowDurationMins": 10080, "resetsAt": 1796659176}
            }
        });
        let snap = CodexAppServerQuotaSnapshot::from_rate_limit_response(&resp);
        let windows = windows_from_app_server_snapshot(&snap, Utc::now());
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].window, "5h");
        assert!((windows[0].remaining_percent - 94.0).abs() < 1e-6);
        assert_eq!(windows[1].window, "weekly");
        assert!((windows[1].remaining_percent - 98.0).abs() < 1e-6);
    }

    #[test]
    fn parses_rollout_fallback_rate_limits() {
        let dir = tempdir().unwrap();
        let file_path = dir.path().join("rollout-test.jsonl");
        let lines = [
            json!({"type": "event_msg", "payload": {"type": "token_count", "rate_limits": {"limit_id": "codex", "primary": {"used_percent": 4.0, "window_minutes": 300, "resets_at": 1796112555}, "secondary": {"used_percent": 1.0, "window_minutes": 10080, "resets_at": 1796659176}}}}).to_string(),
            json!({"type": "event_msg", "payload": {"type": "token_count", "rate_limits": {"limit_id": "codex", "primary": {"used_percent": 12.5, "window_minutes": 300, "resets_at": 1796112555}, "secondary": {"used_percent": 3.0, "window_minutes": 10080, "resets_at": 1796659176}}}}).to_string(),
        ];
        std::fs::write(&file_path, lines.join("\n")).unwrap();
        let windows = parse_rollout_file_rate_limits(&file_path, Utc::now())
            .unwrap()
            .unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].source, "rollout-fallback");
        assert!((windows[0].used_percent - 12.5).abs() < 1e-6);
        assert!((windows[0].remaining_percent - 87.5).abs() < 1e-6);
        assert_eq!(windows[1].window, "weekly");
        assert!((windows[1].used_percent - 3.0).abs() < 1e-6);
    }

    #[test]
    fn prefers_codex_limit_id_over_later_model_specific_bucket() {
        let dir = tempdir().unwrap();
        let file_path = dir.path().join("rollout-multi-limit.jsonl");
        let lines = [
            json!({"type": "event_msg", "payload": {"type": "token_count", "rate_limits": {"limit_id": "codex", "primary": {"used_percent": 15.0, "window_minutes": 300, "resets_at": 1796112555}}}}).to_string(),
            json!({"type": "event_msg", "payload": {"type": "token_count", "rate_limits": {"limit_id": "codex_special", "primary": {"used_percent": 88.0, "window_minutes": 300, "resets_at": 1796112555}}}}).to_string(),
        ];
        std::fs::write(&file_path, lines.join("\n")).unwrap();
        let windows = parse_rollout_file_rate_limits(&file_path, Utc::now())
            .unwrap()
            .unwrap();
        assert_eq!(windows.len(), 1);
        assert!((windows[0].used_percent - 15.0).abs() < 1e-6);
    }

    #[test]
    fn converts_pro_single_weekly_window_snapshot() {
        let resp = json!({
            "rateLimits": {
                "limitId": "codex",
                "limitName": null,
                "primary": {"usedPercent": 22, "windowDurationMins": 10080, "resetsAt": 1796659176},
                "secondary": null
            }
        });
        let snap = CodexAppServerQuotaSnapshot::from_rate_limit_response(&resp);
        let windows = windows_from_app_server_snapshot(&snap, Utc::now());
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].window, "weekly");
        assert!((windows[0].remaining_percent - 78.0).abs() < 1e-6);
    }

    #[test]
    fn reads_plan_type_and_email_from_auth_json_jwt() {
        fn b64url(s: &[u8]) -> String {
            const TABLE: &[u8; 64] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
            let mut out = String::new();
            let mut i = 0;
            while i < s.len() {
                let b0 = s[i];
                let b1 = if i + 1 < s.len() { s[i + 1] } else { 0 };
                let b2 = if i + 2 < s.len() { s[i + 2] } else { 0 };
                out.push(TABLE[(b0 >> 2) as usize] as char);
                out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
                if i + 1 < s.len() {
                    out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
                }
                if i + 2 < s.len() {
                    out.push(TABLE[(b2 & 0x3f) as usize] as char);
                }
                i += 3;
            }
            out
        }

        let dir = tempdir().unwrap();
        let header = b64url(br#"{"alg":"none","typ":"JWT"}"#);
        let claims = b64url(
            br#"{"email":"pro-user@example.com","https://api.openai.com/auth":{"chatgpt_plan_type":"pro"}}"#,
        );
        let jwt = format!("{header}.{claims}.sig");
        std::fs::write(
            dir.path().join("auth.json"),
            json!({
                "auth_mode": "chatgpt",
                "tokens": { "id_token": jwt }
            })
            .to_string(),
        )
        .unwrap();

        let info = read_codex_local_account(dir.path()).unwrap();
        assert_eq!(info.plan_type.as_deref(), Some("pro"));
        assert_eq!(info.email.as_deref(), Some("pro-user@example.com"));
        assert_eq!(info.auth_type.as_deref(), Some("chatgpt"));
        assert!(read_codex_identity(dir.path()).unwrap().1.is_none());
        let key_for = |workspace: &str| {
            std::fs::write(
                dir.path().join("auth.json"),
                json!({
                    "auth_mode": "chatgpt",
                    "tokens": { "id_token": jwt, "account_id": workspace }
                })
                .to_string(),
            )
            .unwrap();
            read_codex_identity(dir.path()).unwrap().1.unwrap()
        };
        assert_ne!(key_for("personal"), key_for("team"));
        assert_eq!(key_for("team").len(), 64);
    }

    #[test]
    fn extracts_plan_type_and_single_window_from_rollout() {
        let dir = tempdir().unwrap();
        let file_path = dir.path().join("rollout-pro.jsonl");
        let line = json!({
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "rate_limits": {
                    "limit_id": "codex",
                    "plan_type": "pro",
                    "primary": {"used_percent": 18.0, "window_minutes": 10080, "resets_at": 1797717336},
                    "secondary": null
                }
            }
        })
        .to_string();
        std::fs::write(&file_path, format!("{line}\n")).unwrap();
        let res = parse_rollout_file_rate_limits_with_account(&file_path, Utc::now())
            .unwrap()
            .unwrap();
        assert_eq!(res.windows.len(), 1);
        assert_eq!(res.windows[0].window, "weekly");
        assert!((res.windows[0].remaining_percent - 82.0).abs() < 1e-6);
        assert_eq!(
            res.account.as_ref().and_then(|a| a.plan_type.as_deref()),
            Some("pro")
        );
    }

    #[test]
    fn prefers_populated_codex_bucket_over_legacy_and_other_models() {
        let resp = json!({
            "rateLimits": {
                "limitId": "legacy",
                "primary": {"usedPercent": 90, "windowDurationMins": 300, "resetsAt": 1796112555}
            },
            "rateLimitsByLimitId": {
                "other_model": {
                    "limitId": "other_model",
                    "primary": {"usedPercent": 80, "windowDurationMins": 300, "resetsAt": 1796112555}
                },
                "codex": {
                    "limitId": "codex",
                    "primary": {"usedPercent": 15, "windowDurationMins": 300, "resetsAt": 1796112555},
                    "secondary": {"usedPercent": 5, "windowDurationMins": 10080, "resetsAt": 1796659176}
                }
            }
        });
        let snap = CodexAppServerQuotaSnapshot::from_rate_limit_response(&resp);
        assert!(snap.quota_read_succeeded);
        assert_eq!(snap.limit_id.as_deref(), Some("codex"));
        assert_eq!(snap.five_hour_quota.as_ref().unwrap().used_percent, 15.0);
    }

    #[test]
    fn falls_back_to_legacy_rate_limits_when_codex_bucket_is_empty() {
        for empty_codex in [
            json!({}),
            json!({"limitId": "codex", "primary": null, "secondary": null}),
        ] {
            let resp = json!({
                "rateLimits": {
                    "limitId": "codex",
                    "primary": {"usedPercent": 12, "windowDurationMins": 300, "resetsAt": 1796112555},
                    "secondary": {"usedPercent": 4, "windowDurationMins": 10080, "resetsAt": 1796659176}
                },
                "rateLimitsByLimitId": {
                    "other_model": {
                        "limitId": "other_model",
                        "primary": {"usedPercent": 99, "windowDurationMins": 300, "resetsAt": 1796112555}
                    },
                    "codex": empty_codex
                }
            });
            let snap = CodexAppServerQuotaSnapshot::from_rate_limit_response(&resp);
            assert!(snap.quota_read_succeeded);
            assert_eq!(snap.five_hour_quota.as_ref().unwrap().used_percent, 12.0);
            assert_eq!(snap.seven_day_quota.as_ref().unwrap().used_percent, 4.0);
        }
    }

    #[test]
    fn local_reading_uses_event_time_and_ignores_stale_forks_other_buckets_and_partial_writes() {
        let dir = tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        std::fs::create_dir(&sessions).unwrap();
        let now = Utc::now();
        let at = now - chrono::Duration::seconds(30);
        let event = |time: DateTime<Utc>, limit: &str, plan: &str, reset: DateTime<Utc>| {
            json!({"timestamp":time,"type":"event_msg","payload":{"type":"token_count",
            "rate_limits":{"limit_id":limit,"plan_type":plan,"primary":{"window_minutes":10080,
            "used_percent":44,"resets_at":reset.timestamp()}}}})
            .to_string()
        };
        let reset = now + chrono::Duration::hours(1);
        let data = [
            event(at, "codex", "prolite", reset),
            event(now, "other", "prolite", reset),
            event(now, "codex", "team", reset),
            event(now, "codex", "prolite", at),
            event(reset, "codex", "prolite", reset),
            r#"{"type":"event_msg","payload":{"rate_limits":"#.into(),
        ]
        .join("\n");
        std::fs::write(sessions.join("rollout-live.jsonl"), data).unwrap();
        std::fs::write(
            sessions.join("rollout-copy.jsonl"),
            event(
                at - chrono::Duration::seconds(10),
                "codex",
                "prolite",
                reset,
            ),
        )
        .unwrap();
        let local = CodexAccountInfo {
            plan_type: Some("prolite".into()),
            auth_type: None,
            email: None,
            source: None,
        };
        let read = |since| latest_local_quota(dir.path(), since, now, Some(&local));
        let result = read(None).unwrap();
        assert_eq!(result.windows.len(), 1);
        let q = &result.windows[0];
        assert_eq!(q.fetched_at, at);
        assert_eq!(q.remaining_percent, 56.);
        assert_eq!(q.source, "codex-session");
        assert_eq!(q.window, "weekly");
        assert!(read(Some(at)).is_none());
        std::fs::write(dir.path().join("auth.json"), "{}").unwrap();
        assert!(read(None).is_none());
    }
}
