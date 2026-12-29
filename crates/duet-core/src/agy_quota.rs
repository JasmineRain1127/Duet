// Ported from farion1231/cc-switch src-tauri/src/services/subscription_agy.rs@92d69a079f263b57784614626186cc32ea881e9d (MIT)

use std::collections::HashSet;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use crate::models::{QuotaWindow, ToolKind};
use crate::paths::{agy_bridge_sock_path, find_agy_executable};

const AGY_USAGE_TIMEOUT: Duration = Duration::from_secs(90);
const AGY_SIDECAR_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_OUTPUT_BYTES: usize = 1024 * 1024; // 1 MiB cap per CodexBar docs/antigravity.md

#[derive(Deserialize)]
struct UsageOutput {
    status: Option<String>,
    command: Option<UsageCommand>,
}

#[derive(Deserialize)]
struct UsageCommand {
    data: Option<UsageData>,
}

#[derive(Deserialize)]
struct UsageData {
    #[serde(default)]
    groups: Vec<UsageGroup>,
}

#[derive(Deserialize)]
struct UsageGroup {
    name: Option<String>,
    #[serde(default)]
    buckets: Vec<UsageBucket>,
}

#[derive(Deserialize)]
struct UsageBucket {
    id: Option<String>,
    window: Option<String>,
    remaining_fraction: Option<f64>,
    reset_time: Option<String>,
    disabled: Option<bool>,
}

pub async fn fetch_agy_quota() -> anyhow::Result<Vec<QuotaWindow>> {
    let use_sidecar = crate::settings::load_settings().agy_sidecar_fast_quota;
    fetch_agy_quota_with_options(use_sidecar, None).await
}

pub async fn fetch_agy_quota_with_options(
    use_sidecar: bool,
    expected_email: Option<&str>,
) -> anyhow::Result<Vec<QuotaWindow>> {
    #[cfg(unix)]
    if use_sidecar {
        let sock_path = agy_bridge_sock_path();
        if sock_path.exists() {
            // This bridge can force a server refresh. Never follow a failed or
            // throttled attempt with a second quota request through another client.
            return fetch_agy_quota_via_sidecar_path(&sock_path, expected_email).await;
        }
    }
    let _ = (use_sidecar, expected_email);
    fetch_agy_quota_via_cli().await
}

#[cfg(unix)]
async fn fetch_agy_quota_via_sidecar_path(
    sock_path: &Path,
    expected_email: Option<&str>,
) -> anyhow::Result<Vec<QuotaWindow>> {
    use tokio::net::UnixStream;

    let payload = tokio::time::timeout(AGY_SIDECAR_TIMEOUT, async {
        let mut stream = UnixStream::connect(sock_path).await?;
        stream
            .write_all(b"{\"action\":\"quota\",\"params\":{}}\n")
            .await?;
        stream.flush().await?;
        let mut reader = BufReader::new(stream).take(MAX_OUTPUT_BYTES as u64);
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        Ok::<String, std::io::Error>(line)
    })
    .await
    .map_err(|_| anyhow::anyhow!("Antigravity sidecar quota 请求超时"))??;

    let resp: Value = serde_json::from_str(payload.trim())
        .map_err(|err| anyhow::anyhow!("Antigravity sidecar 返回无效 JSON: {err}"))?;
    if resp.get("ok").and_then(Value::as_bool) != Some(true) {
        if crate::quota_sync::is_throttled(&payload) {
            return Err(crate::quota_sync::limited_error(&payload));
        }
        let msg = resp
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown sidecar error");
        anyhow::bail!("sidecar error: {msg}");
    }
    let data = resp
        .get("data")
        .ok_or_else(|| anyhow::anyhow!("Antigravity sidecar 缺少 data 字段"))?;

    if let (Some(expected), Some(actual)) = (
        expected_email.map(str::trim).filter(|s| !s.is_empty()),
        data.get("email")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        anyhow::ensure!(
            expected.eq_ignore_ascii_case(actual),
            "Antigravity sidecar 账号与本地账号不一致"
        );
    }

    let groups = data
        .get("groups")
        .ok_or_else(|| anyhow::anyhow!("Antigravity sidecar 缺少 groups 字段"))?;
    parse_sidecar_quota_groups(groups, Utc::now())
        .ok_or_else(|| anyhow::anyhow!("Antigravity sidecar 未返回有效额度窗口"))
}

async fn fetch_agy_quota_via_cli() -> anyhow::Result<Vec<QuotaWindow>> {
    let bin = find_agy_executable()
        .ok_or_else(|| anyhow::anyhow!("未找到 agy CLI 可执行文件"))?;

    let mut command = Command::new(bin);
    #[cfg(unix)]
    let _browser_guard = block_browser_launchers(&mut command)?;

    command
        .args([
            "--print",
            "/usage",
            "--output-format",
            "json",
            "--print-timeout",
            "60s",
        ])
        // Must be lowercase "true" (see CodexBar docs/antigravity.md)
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        // Ensure official subscription login is queried, not API key mode
        .env_remove("GEMINI_API_KEY")
        .env_remove("GOOGLE_GEMINI_BASE_URL")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = command.spawn()?;
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("Missing agy stdout pipe"))?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| anyhow::anyhow!("Missing agy stderr pipe"))?;

    let outcome = tokio::time::timeout(AGY_USAGE_TIMEOUT, async {
        let read_capped = |mut pipe: tokio::process::ChildStdout| async move {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = pipe.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                let remaining = MAX_OUTPUT_BYTES.saturating_sub(buf.len());
                if remaining > 0 {
                    buf.extend_from_slice(&chunk[..n.min(remaining)]);
                }
            }
            Ok::<Vec<u8>, std::io::Error>(buf)
        };
        let read_err = |mut pipe: tokio::process::ChildStderr| async move {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf).await;
            buf
        };

        let (status, stdout, stderr) =
            tokio::join!(child.wait(), read_capped(stdout_pipe), read_err(stderr_pipe));
        Ok::<_, std::io::Error>((status?, stdout?, stderr))
    })
    .await;

    let (status, stdout, stderr) = match outcome {
        Ok(res) => res?,
        Err(_) => {
            let _ = child.start_kill();
            anyhow::bail!("agy /usage 查询超时（90s）");
        }
    };

    if status.success() {
        if let Some(windows) = parse_agy_usage_json(&stdout, Utc::now()) {
            return Ok(windows);
        }
    }
    for output in [&stderr, &stdout] {
        let message = String::from_utf8_lossy(output);
        if crate::quota_sync::is_throttled(&message) {
            return Err(crate::quota_sync::limited_error(&message));
        }
    }
    if !status.success() {
        let err_snippet = String::from_utf8_lossy(&stderr);
        anyhow::bail!(
            "agy /usage 返回非零退出码 ({:?}): {}",
            status.code(),
            err_snippet.chars().take(200).collect::<String>()
        );
    }

    anyhow::bail!("agy /usage 未返回有效额度数据（请确认已完成 agy 登录）")
}

pub fn parse_agy_usage_json(stdout: &[u8], fetched_at: DateTime<Utc>) -> Option<Vec<QuotaWindow>> {
    let output: UsageOutput = serde_json::from_slice(stdout).ok()?;
    if output.status.as_deref() != Some("SUCCESS") {
        return None;
    }
    let groups = output.command?.data?.groups;
    let mut windows = Vec::new();

    for group in groups {
        let group_name = group
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Antigravity")
            .to_string();

        for bucket in group.buckets {
            if bucket.disabled == Some(true) {
                continue;
            }
            let id = bucket.id.as_deref().unwrap_or("");
            let Some(remaining_frac) = bucket.remaining_fraction else {
                continue;
            };
            let window = match bucket.window.as_deref() {
                Some("5h") => "5h".to_string(),
                Some("weekly") => "weekly".to_string(),
                Some(other) if !other.is_empty() => other.to_string(),
                _ => {
                    if id.ends_with("-5h") {
                        "5h".to_string()
                    } else if id.ends_with("-weekly") {
                        "weekly".to_string()
                    } else {
                        continue;
                    }
                }
            };
            // Keep recognized standard buckets and any grouped windows; skip unknown extra sub-tiers
            // only if unlabelled, or preserve all with valid remaining_fraction.
            let remaining_percent = (remaining_frac.clamp(0.0, 1.0)) * 100.0;
            let used_percent = (100.0 - remaining_percent).clamp(0.0, 100.0);
            let resets_at = bucket
                .reset_time
                .as_deref()
                .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok())
                .map(|dt| dt.with_timezone(&Utc))
                .filter(|dt| dt.timestamp() > 0);
            if is_expired_stale_bucket(resets_at, remaining_frac, fetched_at) {
                continue;
            }

            windows.push(QuotaWindow {
                tool: ToolKind::Antigravity,
                group: group_name.clone(),
                window,
                remaining_percent,
                used_percent,
                resets_at,
                source: "agy-cli".to_string(),
                fetched_at,
            });
        }
    }

    if windows.is_empty() {
        None
    } else {
        windows.sort_by_key(|w| sort_key(w));
        Some(windows)
    }
}

fn is_expired_stale_bucket(
    resets_at: Option<DateTime<Utc>>,
    remaining_frac: f64,
    fetched_at: DateTime<Utc>,
) -> bool {
    resets_at.is_some_and(|reset| reset <= fetched_at) && remaining_frac < 1.0
}

pub fn parse_sidecar_quota_groups(groups: &Value, fetched_at: DateTime<Utc>) -> Option<Vec<QuotaWindow>> {
    let group_list = groups.as_array()?;
    let mut windows = Vec::new();
    let mut seen = HashSet::new();

    for group in group_list {
        let raw_group_name = group
            .get("displayName")
            .or_else(|| group.get("name"))
            .or_else(|| group.get("description"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };

        for bucket in buckets {
            if bucket.get("disabled").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let remaining_frac = bucket
                .get("remainingFraction")
                .and_then(Value::as_f64)
                .or_else(|| {
                    bucket
                        .get("remaining")
                        .and_then(|r| r.get("remainingFraction"))
                        .and_then(Value::as_f64)
                })
                .or_else(|| {
                    bucket
                        .get("remaining")
                        .filter(|r| {
                            r.get("case").and_then(Value::as_str) == Some("remainingFraction")
                        })
                        .and_then(|r| r.get("value"))
                        .and_then(Value::as_f64)
                });
            let Some(remaining_frac) = remaining_frac else {
                continue;
            };
            if !remaining_frac.is_finite() || !(0.0..=1.0).contains(&remaining_frac) {
                continue;
            }

            let bucket_id = bucket
                .get("bucketId")
                .or_else(|| bucket.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let window_raw = bucket
                .get("window")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let Some(window) = infer_sidecar_window(window_raw, bucket_id) else {
                continue;
            };

            let resets_at = bucket
                .get("resetTime")
                .or_else(|| bucket.get("reset_time"))
                .and_then(Value::as_str)
                .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok())
                .map(|dt| dt.with_timezone(&Utc))
                .filter(|dt| dt.timestamp() > 0);
            if is_expired_stale_bucket(resets_at, remaining_frac, fetched_at) {
                continue;
            }

            let group_name = normalize_sidecar_group_name(raw_group_name, bucket_id);
            if !seen.insert((group_name.clone(), window.clone())) {
                continue;
            }

            let remaining_percent = remaining_frac * 100.0;
            let used_percent = (100.0 - remaining_percent).clamp(0.0, 100.0);
            windows.push(QuotaWindow {
                tool: ToolKind::Antigravity,
                group: group_name,
                window,
                remaining_percent,
                used_percent,
                resets_at,
                source: "agy-sidecar".to_string(),
                fetched_at,
            });
        }
    }

    if windows.is_empty() {
        None
    } else {
        windows.sort_by_key(|w| sort_key(w));
        Some(windows)
    }
}

fn infer_sidecar_window(window_raw: &str, bucket_id: &str) -> Option<String> {
    let win_lower = window_raw.to_ascii_lowercase();
    let cadence = format!("{win_lower} {}", bucket_id.to_ascii_lowercase());
    if win_lower == "weekly"
        || contains_token(&cadence, "weekly")
        || contains_token(&cadence, "7d")
    {
        return Some("weekly".to_string());
    }
    if win_lower == "5h"
        || contains_token(&cadence, "5h")
        || cadence.contains("5_hour")
        || cadence.contains("5-hour")
        || cadence.contains("5 hour")
        || cadence.contains("5hours")
    {
        return Some("5h".to_string());
    }
    (!window_raw.is_empty()).then(|| window_raw.to_string())
}

fn contains_token(haystack: &str, needle: &str) -> bool {
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == needle)
}

fn normalize_sidecar_group_name(raw_group_name: Option<&str>, bucket_id: &str) -> String {
    let lower_id = bucket_id.to_ascii_lowercase();
    let lower_group = raw_group_name.map(str::to_ascii_lowercase).unwrap_or_default();
    if lower_id.starts_with("gemini") || lower_group.contains("gemini") {
        "Gemini Models".to_string()
    } else if lower_id.starts_with("3p")
        || lower_id.starts_with("claude")
        || lower_id.starts_with("gpt")
        || lower_group.contains("claude")
        || lower_group.contains("gpt")
    {
        "Claude and GPT models".to_string()
    } else {
        raw_group_name.unwrap_or("Antigravity").to_string()
    }
}

#[cfg(unix)]
fn block_browser_launchers(command: &mut Command) -> anyhow::Result<tempfile::TempDir> {
    use std::env;
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir()?;
    let open = dir.path().join("open");
    symlink("/usr/bin/false", &open)?;
    symlink("/usr/bin/false", dir.path().join("xdg-open"))?;
    let inherited_path = env::var_os("PATH");
    let path = env::join_paths(
        std::iter::once(dir.path().to_path_buf()).chain(
            inherited_path
                .as_deref()
                .into_iter()
                .flat_map(env::split_paths),
        ),
    )?;
    command.env("PATH", path).env("BROWSER", open);
    Ok(dir)
}

fn sort_key(w: &QuotaWindow) -> (usize, usize) {
    let group_rank = if w.group.contains("Gemini") {
        0
    } else if w.group.contains("Claude") {
        1
    } else {
        2
    };
    let win_rank = match w.window.as_str() {
        "5h" => 0,
        "weekly" => 1,
        _ => 2,
    };
    (group_rank, win_rank)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_USAGE: &str = include_str!("../tests/fixtures/agy_usage.json");

    #[test]
    fn parses_synthetic_agy_usage_json() {
        let now = DateTime::parse_from_rfc3339("2026-12-01T04:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let windows = parse_agy_usage_json(SAMPLE_USAGE.as_bytes(), now).expect("valid quota");
        assert_eq!(windows.len(), 4);

        assert_eq!(windows[0].group, "Gemini Models");
        assert_eq!(windows[0].window, "5h");
        assert!((windows[0].remaining_percent - 81.25).abs() < 1e-6);
        assert!(windows[0].resets_at.is_some());

        assert_eq!(windows[1].group, "Gemini Models");
        assert_eq!(windows[1].window, "weekly");
        assert!((windows[1].remaining_percent - 62.5).abs() < 1e-6);

        assert_eq!(windows[2].group, "Claude and GPT models");
        assert_eq!(windows[2].window, "5h");
        assert!((windows[2].remaining_percent - 37.5).abs() < 1e-6);

        assert_eq!(windows[3].group, "Claude and GPT models");
        assert_eq!(windows[3].window, "weekly");
        assert!((windows[3].remaining_percent - 12.75).abs() < 1e-6);
    }

    #[test]
    fn rejects_non_success_payload() {
        let bad = br#"{"status":"ERROR","command":{"name":"usage","data":{"groups":[]}}}"#;
        assert!(parse_agy_usage_json(bad, Utc::now()).is_none());
    }

    #[test]
    fn skips_only_disabled_buckets() {
        let raw = br#"{
            "status":"SUCCESS",
            "command":{"data":{"groups":[{"name":"Gemini Models","buckets":[
                {"window":"5h","remaining_fraction":0.1,"disabled":true},
                {"window":"weekly","remaining_fraction":0.6,"disabled":false},
                {"window":"custom","remaining_fraction":0.8}
            ]}]}}
        }"#;
        let windows = parse_agy_usage_json(raw, Utc::now()).unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].window, "weekly");
        assert_eq!(windows[1].window, "custom");
    }

    #[cfg(unix)]
    #[test]
    fn browser_launchers_are_shadowed_in_child_environment() {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            r#"test "$(command -v open)" = "$BROWSER" &&
                test "$(command -v xdg-open)" = "${BROWSER%/open}/xdg-open" &&
                { open; test "$?" -eq 1; } &&
                { xdg-open; test "$?" -eq 1; } &&
                { "$BROWSER"; test "$?" -eq 1; }"#,
        ]);
        let dir = block_browser_launchers(&mut command).unwrap();
        for name in ["open", "xdg-open"] {
            assert_eq!(
                std::fs::read_link(dir.path().join(name)).unwrap(),
                std::path::Path::new("/usr/bin/false")
            );
        }
        let status = command.as_std_mut().status().unwrap();
        assert!(status.success());
    }

    #[test]
    fn treats_epoch_zero_reset_time_as_none() {
        let raw = br#"{
            "status":"SUCCESS",
            "command":{
                "name":"usage",
                "data":{
                    "groups":[{
                        "name":"Claude and GPT models",
                        "buckets":[{
                            "id":"3p-5h",
                            "window":"5h",
                            "remaining_fraction":1.0,
                            "reset_time":"1970-01-01T00:00:00Z"
                        }]
                    }]
                }
            }
        }"#;
        let windows = parse_agy_usage_json(raw, Utc::now()).expect("valid");
        assert_eq!(windows.len(), 1);
        assert!(windows[0].resets_at.is_none());
    }

    #[test]
    fn skips_expired_stale_incomplete_buckets_in_cli_json() {
        let now = DateTime::parse_from_rfc3339("2026-12-16T06:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let raw = br#"{
            "status":"SUCCESS",
            "command":{"data":{"groups":[{"name":"Gemini Models","buckets":[
                {"id":"gemini-5h","window":"5h","remaining_fraction":0.4,"reset_time":"2026-12-16T05:59:00Z"},
                {"id":"gemini-weekly","window":"weekly","remaining_fraction":1.0,"reset_time":"2026-12-16T05:59:00Z"}
            ]}]}}
        }"#;
        let windows = parse_agy_usage_json(raw, now).expect("full expired kept");
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].window, "weekly");
        assert!((windows[0].remaining_percent - 100.0).abs() < 1e-6);
    }

    #[test]
    fn parses_sidecar_quota_groups_variants_and_skips_stale() {
        let now = DateTime::parse_from_rfc3339("2026-12-16T06:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let groups = serde_json::json!([
            {
                "displayName": "Models within this group: Gemini 4 Neon, Gemini 4 Carbon",
                "buckets": [
                    {
                        "bucketId": "gemini-5h",
                        "window": "5h",
                        "remainingFraction": 0.85,
                        "resetTime": "2026-12-16T10:00:00Z"
                    },
                    {
                        "bucketId": "gemini-weekly",
                        "window": "weekly",
                        "remaining": { "case": "remainingFraction", "value": 0.0 },
                        "resetTime": "2026-12-20T00:00:00Z"
                    },
                    {
                        "bucketId": "gemini-stale",
                        "window": "5h",
                        "remainingFraction": 0.2,
                        "resetTime": "2026-12-16T05:00:00Z"
                    }
                ]
            },
            {
                "displayName": "Models within this group: Claude Sonnet 5.5",
                "buckets": [
                    {
                        "bucketId": "3p_5h",
                        "remaining": { "remainingFraction": 0.5 },
                        "resetTime": "2026-12-16T09:00:00Z"
                    },
                    {
                        "bucketId": "3p_weekly",
                        "disabled": true,
                        "remainingFraction": 0.1,
                        "resetTime": "2026-12-20T00:00:00Z"
                    }
                ]
            }
        ]);

        let windows = parse_sidecar_quota_groups(&groups, now).expect("valid sidecar groups");
        assert_eq!(windows.len(), 3);
        assert_eq!(windows[0].group, "Gemini Models");
        assert_eq!(windows[0].window, "5h");
        assert_eq!(windows[0].source, "agy-sidecar");
        assert!((windows[0].remaining_percent - 85.0).abs() < 1e-6);

        assert_eq!(windows[1].group, "Gemini Models");
        assert_eq!(windows[1].window, "weekly");
        assert!((windows[1].remaining_percent - 0.0).abs() < 1e-6);

        assert_eq!(windows[2].group, "Claude and GPT models");
        assert_eq!(windows[2].window, "5h");
        assert!((windows[2].remaining_percent - 50.0).abs() < 1e-6);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unix_sidecar_socket_roundtrip_and_email_mismatch_guard() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use tokio::net::UnixListener;

        let dir = tempfile::tempdir().unwrap();
        let sock_path = dir.path().join("bridge.sock");
        let listener = UnixListener::bind(&sock_path).unwrap();

        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (stream, _) = listener.accept().await.unwrap();
                let (r, mut w) = stream.into_split();
                let mut line = String::new();
                BufReader::new(r).read_line(&mut line).await.unwrap();
                let req: Value = serde_json::from_str(line.trim()).unwrap();
                assert_eq!(req["action"], "quota");
                let resp = serde_json::json!({
                    "ok": true,
                    "data": {
                        "email": "user@example.com",
                        "groups": [{
                            "displayName": "Gemini Models",
                            "buckets": [{
                                "bucketId": "gemini-5h",
                                "window": "5h",
                                "remainingFraction": 0.75,
                                "resetTime": "2099-01-01T00:00:00Z"
                            }]
                        }]
                    }
                });
                w.write_all(format!("{resp}\n").as_bytes()).await.unwrap();
            }
        });

        let windows = fetch_agy_quota_via_sidecar_path(&sock_path, Some("USER@example.com"))
            .await
            .expect("matching email succeeds");
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].source, "agy-sidecar");
        assert!((windows[0].remaining_percent - 75.0).abs() < 1e-6);

        let err = fetch_agy_quota_via_sidecar_path(&sock_path, Some("other@example.com"))
            .await
            .expect_err("mismatched email rejected");
        assert!(err.to_string().contains("不一致"));

        server.await.unwrap();
    }
}
