use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use chrono::{DateTime, Local, Utc};
use memchr::memmem;
use rusqlite::OpenFlags;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::db::{CodexArchiveCursor, CodexArchiveData, CodexUsageKey, DuetDb};
use crate::models::{ToolKind, UsageRecord, UsageSummary};
use crate::paths::{codex_root_dir, duet_db_path};
use crate::pricing::{codex_pricing_tier, CodexSpeedTier};
use crate::usage_agg::{group_usage, summarize_records};

static CODEX_USAGE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
struct TokenBreakdown {
    input_tokens: i64,
    cached_input_tokens: i64,
    cache_write_input_tokens: i64,
    output_tokens: i64,
    reasoning_output_tokens: i64,
    total_tokens: i64,
}

impl TokenBreakdown {
    const ZERO: Self = Self {
        input_tokens: 0,
        cached_input_tokens: 0,
        cache_write_input_tokens: 0,
        output_tokens: 0,
        reasoning_output_tokens: 0,
        total_tokens: 0,
    };

    fn billable_cached_input_tokens(&self) -> i64 {
        self.cached_input_tokens
            .max(0)
            .min(self.input_tokens.max(0))
    }

    fn visible_total_tokens(&self) -> i64 {
        self.total_tokens
            .max(self.input_tokens.saturating_add(self.output_tokens))
    }

    fn is_zero(&self) -> bool {
        self.input_tokens == 0
            && self.cached_input_tokens == 0
            && self.cache_write_input_tokens == 0
            && self.output_tokens == 0
            && self.reasoning_output_tokens == 0
            && self.total_tokens == 0
    }
}

fn codex_usage_lock() -> &'static tokio::sync::Mutex<()> {
    CODEX_USAGE_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

pub async fn load_codex_usage(
    now: DateTime<Utc>,
) -> anyhow::Result<(Vec<UsageRecord>, UsageSummary)> {
    let codex_root = codex_root_dir();
    let db_path = duet_db_path();
    load_codex_usage_with_db(&codex_root, &db_path, now).await
}

pub async fn load_codex_usage_from_paths(
    codex_root: &Path,
    cache_dir: &Path,
    now: DateTime<Utc>,
) -> anyhow::Result<(Vec<UsageRecord>, UsageSummary)> {
    let db_path = cache_dir.join("codex_archives.db");
    load_codex_usage_with_db(codex_root, &db_path, now).await
}

pub async fn load_codex_usage_with_db(
    codex_root: &Path,
    db_path: &Path,
    now: DateTime<Utc>,
) -> anyhow::Result<(Vec<UsageRecord>, UsageSummary)> {
    let _guard = codex_usage_lock().lock().await;
    if let Some(parent) = db_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let root_owned = codex_root.to_path_buf();
    let db_owned = db_path.to_path_buf();
    let records = tokio::task::spawn_blocking(move || {
        let fallback_models = load_state_fallback_models(&root_owned.join("state_5.sqlite"));
        load_rollout_records(&root_owned, &db_owned, &fallback_models)
    })
    .await??;

    let summary = summarize_records(&records, now);
    Ok((records, summary))
}

fn load_state_fallback_models(state_db: &Path) -> HashMap<String, String> {
    if !state_db.is_file() {
        return HashMap::new();
    }
    let Ok(conn) =
        rusqlite::Connection::open_with_flags(state_db, OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return HashMap::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT rollout_path, model FROM threads
         WHERE rollout_path IS NOT NULL AND rollout_path != ''
           AND model IS NOT NULL AND model != ''",
    ) else {
        return HashMap::new();
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for (rollout_path, model) in rows.flatten() {
        let model = model.trim();
        if model.is_empty() {
            continue;
        }
        let key = rollout_path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&rollout_path)
            .to_string();
        if !key.is_empty() {
            map.insert(key, model.to_string());
        }
    }
    map
}

fn load_rollout_records(
    codex_root: &Path,
    db_path: &Path,
    fallback_models: &HashMap<String, String>,
) -> anyhow::Result<Vec<UsageRecord>> {
    let rollout_files = collect_rollout_files(codex_root);
    let mut plain_rollout_keys = HashSet::new();
    for path in &rollout_files {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.ends_with(".jsonl") {
                plain_rollout_keys.insert(name.to_string());
            }
        }
    }

    let root_key = codex_root.to_string_lossy().to_string();
    let mut db = DuetDb::open(db_path)?;
    let mut cursors = db.codex_archive_cursors(&root_key)?;

    let mut present_rel_paths = HashSet::new();
    for path in &rollout_files {
        let rel = rel_key(codex_root, path);
        present_rel_paths.insert(rel.clone());
        let Some(stamp) = file_stamp(path) else {
            continue;
        };
        if cursors.get(&rel).is_some_and(|c| c.stamp == stamp) {
            continue;
        }
        let fallback_model = rollout_key_for_path(path).and_then(|k| fallback_models.get(&k));
        let parsed = if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(".jsonl.zst"))
        {
            parse_zst_archive(path, stamp, fallback_model.map(String::as_str))
        } else {
            parse_plain_jsonl(path, stamp, fallback_model.map(String::as_str))
        };
        match parsed {
            Ok(data) => {
                db.replace_codex_archive(&root_key, &rel, &data)?;
                cursors.insert(rel, data.cursor);
            }
            Err(err) => {
                tracing::warn!("解析 Codex 会话失败 {}: {err}", path.display());
            }
        }
    }

    let stale_paths: Vec<String> = cursors
        .keys()
        .filter(|rel| !present_rel_paths.contains(*rel))
        .cloned()
        .collect();
    for stale in stale_paths {
        db.delete_codex_archive(&root_key, &stale)?;
        cursors.remove(&stale);
    }

    let mut out = Vec::new();
    visit_indexed_records(&db, &root_key, &cursors, &plain_rollout_keys, |_, _, record| {
        out.push(record);
    })?;
    Ok(out)
}

/// Both usage views must discard exactly the same fork/replay records. Retain the
/// physical file key until after de-duplication for project attribution.
pub(crate) fn visit_indexed_records(
    db: &DuetDb,
    root_key: &str,
    cursors: &HashMap<String, CodexArchiveCursor>,
    plain_rollout_keys: &HashSet<String>,
    mut visit: impl FnMut(&str, &str, UsageRecord),
) -> anyhow::Result<()> {
    let mut files: Vec<_> = cursors
        .iter()
        .filter(|(rel, _)| {
            !Path::new(rel)
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".zst"))
                .is_some_and(|k| plain_rollout_keys.contains(k))
        })
        .collect();
    // Prefer the original before any fork that also contains the same response.
    files.sort_unstable_by_key(|(rel, cursor)| {
        (cursor.parent_id.is_some(), rel.ends_with(".zst"), *rel)
    });
    let mut parents = HashMap::new();
    let mut request_counters = HashSet::new();
    for (_, cursor) in &files {
        if !cursor.session_id.is_empty() {
            parents.entry(&cursor.session_id).or_insert(*cursor);
        }
        for key in &cursor.keys {
            if key.response.is_some() {
                request_counters.insert(key.counter);
            }
        }
    }

    let mut daily = db.codex_archive_daily(root_key)?;
    let mut seen_responses = HashSet::new();
    for (rel, cursor) in files {
        let prefix = cursor
            .parent_id
            .as_ref()
            .filter(|id| **id != cursor.session_id)
            .and_then(|id| parents.get(id))
            .map_or(0, |parent| {
                cursor
                    .keys
                    .iter()
                    .zip(&parent.keys)
                    .take_while(|(a, b)| match (a.response, b.response) {
                        (Some(left), Some(right)) => left == right,
                        _ => a.counter == b.counter,
                    })
                    .count()
            });
        // A new review file can start by replaying the previous review's
        // last and cumulative counters, even with no request of its own.
        let mut skip = Vec::new();
        for (i, key) in cursor.keys.iter().enumerate() {
            let duplicate = match key.response {
                Some(id) => !seen_responses.insert(id),
                None => i < prefix || request_counters.contains(&key.counter),
            };
            if duplicate {
                skip.push(i);
            }
        }
        if skip.is_empty() {
            if let Some(rows) = daily.remove(rel) {
                for row in rows {
                    visit(rel, &cursor.session_id, row);
                }
            }
        } else if skip.len() != cursor.keys.len() {
            // Keep the hot path on daily rows. Only overlaps need individual records.
            let events = db.codex_archive_events(root_key, rel)?;
            for (i, event) in events.into_iter().enumerate() {
                if skip.binary_search(&i).is_err() {
                    visit(rel, &cursor.session_id, event);
                }
            }
        }
    }
    Ok(())
}

pub fn collect_rollout_files(codex_root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for sub in ["sessions", "archived_sessions"] {
        let dir = codex_root.join(sub);
        if dir.is_dir() {
            walk_rollout_dir(&dir, &mut files);
        }
    }
    files.sort();
    files
}

fn walk_rollout_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            walk_rollout_dir(&path, out);
        } else if kind.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".jsonl") || n.ends_with(".jsonl.zst"))
        {
            out.push(path);
        }
    }
}

pub(crate) fn rel_key(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn rollout_key_for_path(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    Some(name.strip_suffix(".zst").unwrap_or(name).to_owned())
}

fn file_stamp(path: &Path) -> Option<(i64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos() as i64;
    Some((mtime, meta.len() as i64))
}

fn digest(bytes: &[u8]) -> u128 {
    let hash = Sha256::digest(bytes);
    u128::from_le_bytes(hash[..16].try_into().unwrap())
}

// A fallback match requires both the full thread counter and the single
// request breakdown. Equal token counts on distinct response IDs are valid.
fn counter_key(cumulative: Option<&Value>, last: Option<&Value>) -> u128 {
    let values = [cumulative, last].map(|v| counter_identity(v).map(Option::unwrap_or_default));
    digest(&serde_json::to_vec(&values).unwrap())
}

struct Sample {
    key: CodexUsageKey,
    turn: Option<String>,
    timestamp: DateTime<Utc>,
    model: String,
    pricing_tier: String,
    tokens: TokenBreakdown,
}

/// Only keep parsing state for a few active logs. Cache token counters, never
/// prompts or response text. A replaced or truncated log gets a clean parse.
struct LiveLog {
    path: PathBuf,
    fallback_model: Option<String>,
    offset: u64,
    fingerprint: u128,
    #[cfg(unix)]
    inode: u64,
    parser: RolloutParser,
}

static LIVE_LOGS: std::sync::Mutex<Vec<LiveLog>> = std::sync::Mutex::new(Vec::new());

fn tail_guard(file: &mut File, end: u64) -> std::io::Result<(u128, bool)> {
    let from = end.saturating_sub(512);
    let mut bytes = [0u8; 512];
    let slice = &mut bytes[..(end - from) as usize];
    file.seek(SeekFrom::Start(from))?;
    file.read_exact(slice)?;
    Ok((digest(slice), slice.last() == Some(&b'\n')))
}

fn parse_plain_jsonl(
    path: &Path,
    stamp: (i64, i64),
    fallback_model: Option<&str>,
) -> anyhow::Result<CodexArchiveData> {
    let mut file = File::open(path)?;
    let size = stamp.1 as u64;
    #[cfg(unix)]
    let inode = std::os::unix::fs::MetadataExt::ino(&file.metadata()?);
    let previous = {
        let mut live = LIVE_LOGS.lock().unwrap();
        live.iter()
            .position(|log| log.path == path)
            .map(|pos| live.remove(pos))
    };
    let previous = previous.filter(|log| {
        #[cfg(unix)]
        if log.inode != inode {
            return false;
        }
        size > log.offset
            && log.fallback_model.as_deref() == fallback_model
            && tail_guard(&mut file, log.offset).is_ok_and(|(guard, _)| guard == log.fingerprint)
    });
    let (offset, mut parser) = match previous {
        Some(log) => (log.offset, log.parser),
        None => (0, RolloutParser::new(fallback_model)),
    };
    file.seek(SeekFrom::Start(offset))?;
    parser.append(BufReader::new((&mut file).take(size - offset)))?;
    let archive = parser.archive(stamp);
    // Do not reuse a parser that stopped in the middle of an unfinished line.
    if parser.samples.len() <= 10_000
        && stamp.0 > Utc::now().timestamp_nanos_opt().unwrap_or_default() - 3_600_000_000_000
    {
        let (fingerprint, complete) = tail_guard(&mut file, size)?;
        if complete {
            let mut live = LIVE_LOGS.lock().unwrap();
            if live.len() == 4 {
                live.remove(0);
            }
            live.push(LiveLog {
                path: path.into(),
                fallback_model: fallback_model.map(str::to_owned),
                offset: size,
                fingerprint,
                parser,
                #[cfg(unix)]
                inode,
            });
        }
    }
    Ok(archive)
}

fn parse_zst_archive(
    path: &Path,
    stamp: (i64, i64),
    fallback_model: Option<&str>,
) -> anyhow::Result<CodexArchiveData> {
    let file = File::open(path)?;
    let decoder = zstd::stream::read::Decoder::new(BufReader::new(file))?;
    parse_jsonl_reader(BufReader::new(decoder), stamp, fallback_model)
}

fn parse_jsonl_reader<R: BufRead>(
    reader: R,
    stamp: (i64, i64),
    fallback_model: Option<&str>,
) -> anyhow::Result<CodexArchiveData> {
    let mut parser = RolloutParser::new(fallback_model);
    parser.append(reader)?;
    Ok(parser.archive(stamp))
}

fn is_internal_non_billable_model(model: &str) -> bool {
    model.trim().eq_ignore_ascii_case("codex-auto-review")
}

#[derive(Default)]
struct RolloutParser {
    session_id: String,
    parent_id: Option<String>,
    current_model: Option<String>,
    current_speed: CodexSpeedTier,
    turn_models: HashMap<String, String>,
    cumulative: Option<TokenBreakdown>,
    seen_event_keys: HashSet<(DateTime<Utc>, Option<String>, u128)>,
    current_turn: Option<String>,
    samples: Vec<Sample>,
    request_turns: HashSet<String>,
    request_values: HashSet<TokenBreakdown>,
    response_ids: HashSet<u128>,
}

impl RolloutParser {
    fn new(fallback_model: Option<&str>) -> Self {
        Self {
            current_model: fallback_model
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            ..Default::default()
        }
    }

    fn append(&mut self, mut reader: impl BufRead) -> anyhow::Result<()> {
        let mut buf = Vec::with_capacity(8192);
        loop {
            buf.clear();
            let read = reader.read_until(b'\n', &mut buf)?;
            if read == 0 {
                break;
            }
            if memmem::find(&buf, b"token_count").is_none()
                && memmem::find(&buf, b"token_usage_record").is_none()
                && memmem::find(&buf, b"turn_context").is_none()
                && memmem::find(&buf, b"session_meta").is_none()
                && memmem::find(&buf, b"thread_settings_applied").is_none()
            {
                continue;
            }
            let Ok(value) = serde_json::from_slice::<Value>(&buf) else {
                continue;
            };
            let Some(payload) = value.get("payload").filter(|v| v.is_object()) else {
                continue;
            };
            match value.get("type").and_then(Value::as_str) {
                Some("session_meta") => {
                    if let Some(id) = json_string(payload.get("id")) {
                        self.session_id = id;
                    }
                    if self.parent_id.is_none() {
                        self.parent_id = json_string(payload.get("forked_from_id"));
                    }
                    if let Some(model) = json_string(payload.get("model")) {
                        self.current_model = Some(model);
                    }
                }
                Some("turn_context") => {
                    self.current_turn = json_string(payload.get("turn_id"));
                    if let Some(model) = json_string(payload.get("model")) {
                        self.current_model = Some(model.clone());
                        if let Some(turn_id) = json_string(payload.get("turn_id")) {
                            self.turn_models.insert(turn_id, model);
                        }
                    }
                    // turn_context is partial: only overwrite speed when service_tier is present.
                    if let Some(tier_val) = payload.get("service_tier") {
                        self.current_speed = CodexSpeedTier::parse(tier_val.as_str());
                    }
                }
                Some(kind @ ("token_usage_record" | "event_msg")) => {
                    if kind == "event_msg"
                        && payload.get("type").and_then(Value::as_str)
                            == Some("thread_settings_applied")
                    {
                        if let Some(ts) =
                            payload.get("thread_settings").filter(|v| v.is_object())
                        {
                            // thread_settings_applied is a complete snapshot; absent means Standard.
                            self.current_speed = CodexSpeedTier::parse(
                                ts.get("service_tier").and_then(Value::as_str),
                            );
                            if let Some(model) = json_string(ts.get("model")) {
                                self.current_model = Some(model);
                            }
                        }
                        continue;
                    }
                    let Some(timestamp) = json_date(value.get("timestamp"))
                        .or_else(|| json_date(payload.get("timestamp")))
                    else {
                        continue;
                    };
                    let turn =
                        json_string(payload.get("turn_id")).or_else(|| self.current_turn.clone());
                    let (key, tokens) = if kind == "token_usage_record" {
                        let Some(usage) = payload.get("usage").filter(|v| v.is_object()) else {
                            continue;
                        };
                        let Some(tokens) = sample_tokens(usage, &TokenBreakdown::ZERO)
                            .filter(|t| t.visible_total_tokens() > 0)
                        else {
                            continue;
                        };
                        let synthetic_id;
                        let id = match payload
                            .get("response_id")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|id| !id.is_empty())
                        {
                            Some(id) => id,
                            None => {
                                synthetic_id = format!(
                                    "synthetic:{}:{}:{}",
                                    timestamp.timestamp_nanos_opt().unwrap_or(0),
                                    tokens.total_tokens,
                                    self.samples.len()
                                );
                                &synthetic_id
                            }
                        };
                        let response = digest(id.as_bytes());
                        if let Some(turn) = &turn {
                            self.request_turns.insert(turn.clone());
                        }
                        self.request_values.insert(tokens.clone());
                        if !self.response_ids.insert(response) {
                            continue;
                        }
                        let counter = payload
                            .get("thread_token_usage")
                            .filter(|v| v.is_object())
                            .map_or(response, |v| counter_key(Some(v), Some(usage)));
                        (
                            CodexUsageKey {
                                counter,
                                response: Some(response),
                            },
                            tokens,
                        )
                    } else {
                        if payload.get("type").and_then(Value::as_str) != Some("token_count") {
                            continue;
                        }
                        let Some(info) = payload.get("info").filter(|v| v.is_object()) else {
                            continue;
                        };
                        let cum = info.get("total_token_usage").filter(|v| v.is_object());
                        let last = info.get("last_token_usage").filter(|v| v.is_object());
                        let Some(tokens) = normalize_counter(cum, last, &mut self.cumulative)
                        else {
                            continue;
                        };
                        let counter = counter_key(cum, last);
                        if !self
                            .seen_event_keys
                            .insert((timestamp, turn.clone(), counter))
                        {
                            continue;
                        }
                        (
                            CodexUsageKey {
                                counter,
                                response: None,
                            },
                            tokens,
                        )
                    };
                    let model = json_string(payload.get("model"))
                        .filter(|m| !m.trim().is_empty() && m != "unknown")
                        .or_else(|| {
                            turn.as_ref()
                                .and_then(|id| self.turn_models.get(id))
                                .cloned()
                        })
                        .or_else(|| self.current_model.clone())
                        .unwrap_or_else(|| "unknown".to_string());
                    // Internal guardian auto-reviews are excluded from OpenAI profile totals & billing.
                    if is_internal_non_billable_model(&model) {
                        continue;
                    }
                    let pricing_tier = codex_pricing_tier(
                        &model,
                        self.current_speed,
                        timestamp.timestamp(),
                        tokens.input_tokens.max(0) as u64,
                    )
                    .to_owned();
                    self.samples.push(Sample {
                        key,
                        turn,
                        timestamp,
                        model,
                        pricing_tier,
                        tokens,
                    });
                }
                _ => {}
            }
        }

        Ok(())
    }

    fn archive(&self, stamp: (i64, i64)) -> CodexArchiveData {
        let mut keys = Vec::new();
        let mut events = Vec::new();
        for Sample {
            key,
            turn,
            timestamp,
            model,
            pricing_tier,
            tokens,
        } in &self.samples
        {
            // Rollouts can span a client upgrade. Only retire the legacy stream
            // for turns with usable request records. Keep old turns in the file.
            if key.response.is_none()
                && match turn {
                    Some(id) if !self.request_turns.is_empty() => self.request_turns.contains(id),
                    _ => self.request_values.contains(tokens),
                }
            {
                continue;
            }
            let date = timestamp.with_timezone(&Local).date_naive().to_string();
            let rec = UsageRecord {
                date,
                utc_date: timestamp.date_naive().to_string(),
                tool: ToolKind::Codex,
                model: model.clone(),
                pricing_tier: pricing_tier.clone(),
                input: tokens.input_tokens as u64,
                cached_input: tokens.billable_cached_input_tokens() as u64,
                output: tokens.output_tokens as u64,
                reasoning: tokens.reasoning_output_tokens as u64,
                total: tokens.visible_total_tokens() as u64,
            };
            keys.push(*key);
            events.push(rec);
        }

        let mut rows = group_usage(events.iter().cloned());
        rows.sort_by(|a, b| {
            a.date
                .cmp(&b.date)
                .then_with(|| a.utc_date.cmp(&b.utc_date))
                .then_with(|| a.model.cmp(&b.model))
                .then_with(|| a.pricing_tier.cmp(&b.pricing_tier))
        });
        CodexArchiveData {
            cursor: CodexArchiveCursor {
                stamp,
                session_id: self.session_id.clone(),
                parent_id: self.parent_id.clone(),
                keys,
            },
            rows,
            events,
        }
    }
}

fn json_string(value: Option<&Value>) -> Option<String> {
    value.and_then(|v| {
        if let Some(s) = v.as_str() {
            (!s.is_empty()).then(|| s.to_string())
        } else {
            v.as_number().map(|n| n.to_string())
        }
    })
}

fn json_date(value: Option<&Value>) -> Option<DateTime<Utc>> {
    value.and_then(|v| {
        if let Some(s) = v.as_str() {
            s.parse::<DateTime<Utc>>().ok()
        } else if let Some(n) = v.as_f64() {
            let seconds = if n > 10_000_000_000.0 { n / 1000.0 } else { n };
            DateTime::from_timestamp(seconds as i64, 0)
        } else {
            None
        }
    })
}

fn json_i64(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    })
}

fn counter_identity(value: Option<&Value>) -> [Option<i64>; 6] {
    [
        value.and_then(|v| json_i64(v, "input_tokens")),
        value.and_then(|v| json_i64(v, "cached_input_tokens")),
        value.and_then(|v| json_i64(v, "cache_write_input_tokens")),
        value.and_then(|v| json_i64(v, "output_tokens")),
        value.and_then(|v| json_i64(v, "reasoning_output_tokens")),
        value.and_then(|v| json_i64(v, "total_tokens")),
    ]
}

fn sample_tokens(value: &Value, previous: &TokenBreakdown) -> Option<TokenBreakdown> {
    let numbers = counter_identity(Some(value));
    if numbers.iter().flatten().any(|n| *n < 0) || numbers.iter().all(Option::is_none) {
        return None;
    }
    let input = json_i64(value, "input_tokens").unwrap_or(previous.input_tokens);
    let output = json_i64(value, "output_tokens").unwrap_or(previous.output_tokens);
    Some(TokenBreakdown {
        input_tokens: input,
        cache_write_input_tokens: json_i64(value, "cache_write_input_tokens")
            .unwrap_or(previous.cache_write_input_tokens)
            .min(input),
        cached_input_tokens: json_i64(value, "cached_input_tokens")
            .unwrap_or(previous.cached_input_tokens)
            .min(input),
        output_tokens: output,
        reasoning_output_tokens: json_i64(value, "reasoning_output_tokens")
            .unwrap_or(previous.reasoning_output_tokens)
            .min(output),
        total_tokens: json_i64(value, "total_tokens").unwrap_or(input.saturating_add(output)),
    })
}

fn normalize_counter(
    cumulative: Option<&Value>,
    last: Option<&Value>,
    state: &mut Option<TokenBreakdown>,
) -> Option<TokenBreakdown> {
    let last = last
        .and_then(|v| sample_tokens(v, &TokenBreakdown::ZERO))
        .filter(|v| !v.is_zero());
    let Some(raw) = cumulative else {
        return last;
    };
    let previous = state.clone().unwrap_or_default();
    let Some(observed) = sample_tokens(raw, &previous) else {
        return last;
    };
    if state.is_none()
        || (json_i64(raw, "total_tokens").is_some_and(|n| n < previous.total_tokens)
            && json_i64(raw, "input_tokens").is_some_and(|n| n < previous.input_tokens))
    {
        *state = Some(observed.clone());
        return last.or(Some(observed)).filter(|v| !v.is_zero());
    }
    let high = TokenBreakdown {
        cache_write_input_tokens: previous
            .cache_write_input_tokens
            .max(observed.cache_write_input_tokens),
        input_tokens: previous.input_tokens.max(observed.input_tokens),
        cached_input_tokens: previous
            .cached_input_tokens
            .max(observed.cached_input_tokens),
        output_tokens: previous.output_tokens.max(observed.output_tokens),
        reasoning_output_tokens: previous
            .reasoning_output_tokens
            .max(observed.reasoning_output_tokens),
        total_tokens: previous.total_tokens.max(observed.total_tokens),
    };
    let total = high.total_tokens - previous.total_tokens;
    let output = (high.output_tokens - previous.output_tokens).min(total);
    let input = (high.input_tokens - previous.input_tokens).min(total - output);
    let delta = TokenBreakdown {
        cache_write_input_tokens: (high.cache_write_input_tokens
            - previous.cache_write_input_tokens)
            .min(input),
        input_tokens: input,
        cached_input_tokens: (high.cached_input_tokens - previous.cached_input_tokens).min(input),
        output_tokens: output,
        reasoning_output_tokens: (high.reasoning_output_tokens - previous.reasoning_output_tokens)
            .min(output),
        total_tokens: total,
    };
    *state = Some(high);
    if delta.is_zero() {
        None
    } else {
        last.or(Some(delta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_zst(path: &Path, lines: &[&str]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let file = File::create(path).unwrap();
        let mut encoder = zstd::stream::write::Encoder::new(file, 1).unwrap();
        for line in lines {
            encoder.write_all(line.as_bytes()).unwrap();
            encoder.write_all(b"\n").unwrap();
        }
        encoder.finish().unwrap();
    }

    #[tokio::test]
    async fn parses_zst_archives_dedups_forks_and_plain_rollouts_with_sqlite_cache() {
        let dir = tempfile::tempdir().unwrap();
        let codex_root = dir.path().join("codex");
        let db_path = dir.path().join("duet.db");

        let parent_lines = [
            r#"{"timestamp":"2026-05-10T10:00:00Z","type":"session_meta","payload":{"id":"sess-parent"}}"#,
            r#"{"timestamp":"2026-05-10T10:00:01Z","type":"turn_context","payload":{"turn_id":"t-1","model":"gpt-6.2-sol"}}"#,
            r#"{"timestamp":"2026-05-10T10:00:05Z","type":"event_msg","payload":{"type":"token_count","turn_id":"t-1","info":{"last_token_usage":{"input_tokens":100,"cached_input_tokens":20,"output_tokens":40,"reasoning_output_tokens":10,"total_tokens":140},"total_token_usage":{"input_tokens":100,"cached_input_tokens":20,"output_tokens":40,"reasoning_output_tokens":10,"total_tokens":140}}}}"#,
            r#"{"timestamp":"2026-05-10T10:00:05Z","type":"event_msg","payload":{"type":"token_count","turn_id":"t-1","info":{"last_token_usage":{"input_tokens":100,"cached_input_tokens":20,"output_tokens":40,"reasoning_output_tokens":10,"total_tokens":140},"total_token_usage":{"input_tokens":100,"cached_input_tokens":20,"output_tokens":40,"reasoning_output_tokens":10,"total_tokens":140}}}}"#,
        ];
        write_zst(
            &codex_root.join("archived_sessions/rollout-parent.jsonl.zst"),
            &parent_lines,
        );

        let child_lines = [
            r#"{"timestamp":"2026-05-11T10:00:00Z","type":"session_meta","payload":{"id":"sess-child","forked_from_id":"sess-parent"}}"#,
            r#"{"timestamp":"2026-05-10T10:00:01Z","type":"turn_context","payload":{"turn_id":"t-1","model":"gpt-6.2-sol"}}"#,
            r#"{"timestamp":"2026-05-10T10:00:05Z","type":"event_msg","payload":{"type":"token_count","turn_id":"t-1","info":{"last_token_usage":{"input_tokens":100,"cached_input_tokens":20,"output_tokens":40,"reasoning_output_tokens":10,"total_tokens":140},"total_token_usage":{"input_tokens":100,"cached_input_tokens":20,"output_tokens":40,"reasoning_output_tokens":10,"total_tokens":140}}}}"#,
            r#"{"timestamp":"2026-05-11T10:00:10Z","type":"turn_context","payload":{"turn_id":"t-2","model":"gpt-6.2-astra"}}"#,
            r#"{"timestamp":"2026-05-11T10:00:15Z","type":"event_msg","payload":{"type":"token_count","turn_id":"t-2","info":{"last_token_usage":{"input_tokens":50,"cached_input_tokens":0,"output_tokens":25,"reasoning_output_tokens":5,"total_tokens":75},"total_token_usage":{"input_tokens":150,"cached_input_tokens":20,"output_tokens":65,"reasoning_output_tokens":15,"total_tokens":215}}}}"#,
        ];
        write_zst(
            &codex_root.join("sessions/2026/05/11/rollout-child.jsonl.zst"),
            &child_lines,
        );

        // Also create a plain .jsonl + matching .jsonl.zst to verify plain takes precedence without double-counting
        let dup_plain = codex_root.join("sessions/2026/05/12/rollout-dup.jsonl");
        std::fs::create_dir_all(dup_plain.parent().unwrap()).unwrap();
        let dup_lines = [
            r#"{"timestamp":"2026-05-12T10:00:00Z","type":"session_meta","payload":{"id":"sess-dup"}}"#,
            r#"{"timestamp":"2026-05-12T10:00:01Z","type":"turn_context","payload":{"turn_id":"t-1","model":"gpt-6.2-sol"}}"#,
            r#"{"timestamp":"2026-05-12T10:00:05Z","type":"event_msg","payload":{"type":"token_count","turn_id":"t-1","info":{"last_token_usage":{"input_tokens":200,"cached_input_tokens":0,"output_tokens":100,"reasoning_output_tokens":0,"total_tokens":300},"total_token_usage":{"input_tokens":200,"cached_input_tokens":0,"output_tokens":100,"reasoning_output_tokens":0,"total_tokens":300}}}}"#,
        ];
        std::fs::write(&dup_plain, dup_lines.join("\n") + "\n").unwrap();
        write_zst(
            &codex_root.join("archived_sessions/rollout-dup.jsonl.zst"),
            &dup_lines,
        );

        let now = Utc::now();
        let (records1, _) = load_codex_usage_with_db(&codex_root, &db_path, now)
            .await
            .unwrap();
        let total1: u64 = records1.iter().map(|r| r.total).sum();
        // parent: 140 (duplicate line ignored), child: 75 (140 prefix stripped), dup: 300 (counted once)
        assert_eq!(total1, 140 + 75 + 300);

        // Second run hits SQLite cache and yields identical totals
        let (records2, _) = load_codex_usage_with_db(&codex_root, &db_path, now)
            .await
            .unwrap();
        let total2: u64 = records2.iter().map(|r| r.total).sum();
        assert_eq!(total2, total1);
    }

    #[tokio::test]
    async fn request_ids_win_over_counters_replays_and_archived_copies() {
        use serde_json::json;
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("duet.db");
        let root = tmp.path().join("codex");
        let sessions = root.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let now = Utc::now();
        let usage = json!({"input_tokens":100, "cached_input_tokens":80, "output_tokens":10,
                           "reasoning_output_tokens":4, "total_tokens":110});
        let cumulative = json!({"input_tokens":500, "cached_input_tokens":300, "output_tokens":60, "total_tokens":560});
        let request = |id: &str| {
            json!({"type":"token_usage_record", "timestamp":now, "payload":{
                "turn_id":"modern", "response_id":id, "model":"gpt-5.4", "usage":usage,
                "thread_token_usage":cumulative
            }})
            .to_string()
        };
        let replay = json!({"type":"event_msg", "timestamp":now, "payload":{
            "type":"token_count","info":{"last_token_usage":usage,"total_token_usage":cumulative}
        }})
        .to_string();
        let old = json!({"type":"event_msg", "timestamp":now, "payload":{
            "type":"token_count","turn_id":"old","info":{"last_token_usage":{"input_tokens":9,"output_tokens":3}}
        }}).to_string();
        let context = json!({"type":"turn_context","timestamp":now,"payload":{"turn_id":"modern","model":"context-model"}}).to_string();
        // Same amount, different IDs. The second response is a compaction
        // with no token_count of its own. The older turn must survive.
        std::fs::write(
            sessions.join("main.jsonl"),
            [
                old,
                context,
                replay.clone(),
                request("a"),
                request("a"),
                request("b"),
            ]
            .join("\n"),
        )
        .unwrap();
        std::fs::write(sessions.join("review.jsonl"), &replay).unwrap();
        write_zst(
            &root.join("archived_sessions/copy.jsonl.zst"),
            &[&request("a")],
        );

        for _ in 0..2 {
            let (rows, summary) = load_codex_usage_with_db(&root, &db, now).await.unwrap();
            assert_eq!(rows.iter().map(|r| r.total).sum::<u64>(), 232);
            let row = summary
                .by_model
                .iter()
                .find(|r| r.model == "gpt-5.4")
                .unwrap();
            assert_eq!(
                (
                    row.input,
                    row.cached_input,
                    row.output,
                    row.reasoning,
                    row.total
                ),
                (200, 160, 20, 8, 220)
            );
            assert_eq!(row.estimated_cost_usd, Some(0.00044));
            assert_eq!(summary.unpriced_tokens_30d, 12);
        }
        // Removing one source must not leave its cached responses counted.
        std::fs::remove_file(sessions.join("main.jsonl")).unwrap();
        let (_, summary) = load_codex_usage_with_db(&root, &db, now).await.unwrap();
        assert_eq!(summary.today_tokens, 110);
    }

    #[test]
    fn invalid_request_does_not_suppress_legacy_counters() {
        let data = [
            r#"{"type":"event_msg","timestamp":"2026-12-17T18:30:00Z","payload":{"turn_id":"a","type":"token_count","info":{"last_token_usage":{"input_tokens":7,"output_tokens":3}}}}"#,
            r#"{"type":"token_usage_record","timestamp":"2026-12-17T18:30:00Z","payload":{"turn_id":"a","response_id":"bad","usage":{"input_tokens":-7}}}"#,
        ].join("\n");
        let archive = parse_jsonl_reader(data.as_bytes(), (0, 0), None).unwrap();
        assert_eq!(archive.rows[0].total, 10);
        assert_eq!(archive.rows[0].utc_date, "2026-12-17");
    }

    #[tokio::test]
    async fn concurrent_loads_serialize_without_index_busy_error() {
        let dir = tempfile::tempdir().unwrap();
        let codex_root = dir.path().join("codex");
        let db_path = dir.path().join("duet.db");

        let now = Utc::now();
        let ts0 = (now - chrono::Duration::seconds(30)).to_rfc3339();
        let ts1 = (now - chrono::Duration::seconds(20)).to_rfc3339();
        let ts2 = (now - chrono::Duration::seconds(10)).to_rfc3339();
        let date_dir = now.format("%Y/%m/%d").to_string();
        let plain = codex_root.join(format!("sessions/{date_dir}/rollout-conc.jsonl"));
        std::fs::create_dir_all(plain.parent().unwrap()).unwrap();
        let lines = [
            format!(
                r#"{{"timestamp":"{ts0}","type":"session_meta","payload":{{"id":"sess-conc"}}}}"#
            ),
            format!(
                r#"{{"timestamp":"{ts1}","type":"turn_context","payload":{{"turn_id":"t-1","model":"gpt-6.2-sol"}}}}"#
            ),
            format!(
                r#"{{"timestamp":"{ts2}","type":"event_msg","payload":{{"type":"token_count","turn_id":"t-1","info":{{"last_token_usage":{{"input_tokens":10,"cached_input_tokens":0,"output_tokens":5,"reasoning_output_tokens":0,"total_tokens":15}},"total_token_usage":{{"input_tokens":10,"cached_input_tokens":0,"output_tokens":5,"reasoning_output_tokens":0,"total_tokens":15}}}}}}}}"#
            ),
        ];
        std::fs::write(&plain, lines.join("\n") + "\n").unwrap();

        let (r1, r2) = tokio::join!(
            load_codex_usage_with_db(&codex_root, &db_path, now),
            load_codex_usage_with_db(&codex_root, &db_path, now),
        );
        assert_eq!(r1.unwrap().1.thirty_day_tokens, 15);
        assert_eq!(r2.unwrap().1.thirty_day_tokens, 15);
    }

    #[test]
    fn live_appends_partial_writes_and_truncation_match_full_parse() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("rollout-test.jsonl");
        let event = |id| {
            format!(
                "{}\n",
                serde_json::json!({
            "type":"token_usage_record","timestamp":"2026-12-17T18:30:00Z",
            "payload":{"turn_id":"t","response_id":format!("r{id}"),"usage":{"input_tokens":7,"output_tokens":3}}})
            )
        };
        let verify = |total| {
            let stamp = file_stamp(&path).unwrap();
            let hot = parse_plain_jsonl(&path, stamp, None).unwrap();
            let all = std::fs::read(&path).unwrap();
            let cold = parse_jsonl_reader(all.as_slice(), stamp, None).unwrap();
            for archive in [hot, cold] {
                assert_eq!(archive.rows.iter().map(|r| r.total).sum::<u64>(), total);
            }
        };
        let append = |chunk: &str| {
            std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(chunk.as_bytes())
                .unwrap();
        };
        std::fs::write(&path, event(1)).unwrap();
        verify(10);
        append(&event(2));
        verify(20);
        append(&event(3)[..40]);
        verify(20);
        append(&event(3)[40..]);
        verify(30);
        std::fs::write(&path, event(4)).unwrap();
        verify(10);
    }

    #[tokio::test]
    async fn excludes_auto_review_keeps_subagents_tracks_tiers_and_synthetic_ids() {
        let dir = tempfile::tempdir().unwrap();
        let codex_root = dir.path().join("codex");
        let db_path = dir.path().join("duet.db");
        let now = Utc::now();
        let ts = now.to_rfc3339();
        let day_dir = codex_root.join(format!("sessions/{}", now.format("%Y/%m/%d")));
        std::fs::create_dir_all(&day_dir).unwrap();

        // Main thread: priority (fast) -> partial turn_context (stays fast) -> >272k (fast,long_context)
        // -> thread_settings_applied without service_tier (resets to standard) -> missing response_id
        let main_lines = [
            serde_json::json!({"timestamp": &ts, "type": "session_meta", "payload": {"id": "main-1"}}).to_string(),
            serde_json::json!({"timestamp": &ts, "type": "event_msg", "payload": {"type": "thread_settings_applied", "thread_settings": {"model": "gpt-6.3-astra", "service_tier": "priority"}}}).to_string(),
            serde_json::json!({"timestamp": &ts, "type": "token_usage_record", "payload": {"turn_id": "t1", "response_id": "r1", "model": "gpt-6.3-astra", "usage": {"input_tokens": 1000, "cached_input_tokens": 0, "output_tokens": 100, "total_tokens": 1100}}}).to_string(),
            serde_json::json!({"timestamp": &ts, "type": "turn_context", "payload": {"turn_id": "t2", "model": "gpt-6.3-astra"}}).to_string(),
            serde_json::json!({"timestamp": &ts, "type": "token_usage_record", "payload": {"turn_id": "t2", "response_id": "r2", "model": "gpt-6.3-astra", "usage": {"input_tokens": 300_000, "cached_input_tokens": 0, "output_tokens": 100, "total_tokens": 300_100}}}).to_string(),
            serde_json::json!({"timestamp": &ts, "type": "event_msg", "payload": {"type": "thread_settings_applied", "thread_settings": {"model": "gpt-6.3-astra"}}}).to_string(),
            serde_json::json!({"timestamp": &ts, "type": "token_usage_record", "payload": {"turn_id": "t3", "model": "gpt-6.3-astra", "usage": {"input_tokens": 500, "cached_input_tokens": 0, "output_tokens": 50, "total_tokens": 550}}}).to_string(),
        ];
        std::fs::write(day_dir.join("rollout-main.jsonl"), main_lines.join("\n") + "\n").unwrap();

        // Spawned subagent on gpt-6.3-astra MUST be included
        let sub_lines = [
            serde_json::json!({"timestamp": &ts, "type": "session_meta", "payload": {"id": "sub-1", "forked_from_id": "main-1", "source": {"subagent": {"thread_spawn": {"parent_thread_id": "main-1"}}}}}).to_string(),
            serde_json::json!({"timestamp": &ts, "type": "token_usage_record", "payload": {"turn_id": "s1", "response_id": "sr1", "model": "gpt-6.3-astra", "usage": {"input_tokens": 200, "cached_input_tokens": 0, "output_tokens": 20, "total_tokens": 220}}}).to_string(),
        ];
        std::fs::write(day_dir.join("rollout-sub.jsonl"), sub_lines.join("\n") + "\n").unwrap();

        // Internal codex-auto-review guardian MUST be excluded
        let ar_lines = [
            serde_json::json!({"timestamp": &ts, "type": "session_meta", "payload": {"id": "ar-1", "source": {"subagent": "other"}}}).to_string(),
            serde_json::json!({"timestamp": &ts, "type": "turn_context", "payload": {"turn_id": "a1", "model": "codex-auto-review"}}).to_string(),
            serde_json::json!({"timestamp": &ts, "type": "token_usage_record", "payload": {"turn_id": "a1", "response_id": "ar-r1", "model": "codex-auto-review", "usage": {"input_tokens": 99_999, "cached_input_tokens": 0, "output_tokens": 1_000, "total_tokens": 100_999}}}).to_string(),
        ];
        std::fs::write(day_dir.join("rollout-ar.jsonl"), ar_lines.join("\n") + "\n").unwrap();

        let (rows, summary) = load_codex_usage_with_db(&codex_root, &db_path, now)
            .await
            .unwrap();
        assert_eq!(summary.unpriced_tokens_30d, 0);
        assert_eq!(summary.today_tokens, 1100 + 300_100 + 550 + 220);

        let tiers: HashMap<String, u64> = rows
            .into_iter()
            .map(|r| (r.pricing_tier, r.total))
            .fold(HashMap::new(), |mut acc, (k, v)| {
                *acc.entry(k).or_default() += v;
                acc
            });
        assert_eq!(tiers.get("fast").copied(), Some(1100));
        assert_eq!(tiers.get("fast,long_context").copied(), Some(300_100));
        assert_eq!(tiers.get("").copied(), Some(550 + 220));
    }
}
