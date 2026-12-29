// Ported from farion1231/cc-switch src-tauri/src/services/session_usage_agy.rs@92d69a079f263b57784614626186cc32ea881e9d (MIT)
// and farion1231/cc-switch src-tauri/src/session_manager/providers/agy.rs@92d69a079f263b57784614626186cc32ea881e9d (MIT)

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Local, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::db::DuetDb;
use crate::models::{ToolKind, UsageRecord, UsageSummary};
use crate::paths::{duet_db_path, gemini_root_dir};
use crate::usage_agg::{group_usage, summarize_records};

pub fn agy_brain_roots() -> Vec<PathBuf> {
    let gemini = gemini_root_dir();
    vec![
        gemini.join("antigravity-cli").join("brain"),
        gemini.join("antigravity").join("brain"),
        gemini.join("antigravity-ide").join("brain"),
        gemini.join("antigravity-acp").join("brain"),
    ]
}

pub fn transcript_paths(roots: &[PathBuf]) -> impl Iterator<Item = PathBuf> + '_ {
    roots
        .iter()
        .flat_map(|root| transcript_candidates(root))
        .map(|(_, path)| path)
}

pub fn latest_agy_transcript_mtime(roots: &[PathBuf]) -> Option<DateTime<Utc>> {
    transcript_paths(roots)
        .filter_map(|path| {
            let meta = fs::symlink_metadata(path).ok()?;
            meta.is_file().then_some(meta.modified().ok()?)
        })
        .max()
        .map(DateTime::<Utc>::from)
}

pub fn load_agy_usage(now: DateTime<Utc>) -> anyhow::Result<(Vec<UsageRecord>, UsageSummary)> {
    let mut db = DuetDb::open(&duet_db_path())?;
    let roots = agy_brain_roots();
    load_agy_usage_from_roots(&mut db, &roots, now)
}

pub fn load_agy_usage_from_roots(
    db: &mut DuetDb,
    roots: &[PathBuf],
    now: DateTime<Utc>,
) -> anyhow::Result<(Vec<UsageRecord>, UsageSummary)> {
    let files = collect_transcript_files(roots);
    let mut active = HashSet::new();
    for (session_id, path) in files {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let mtime_ns = metadata_modified_nanos(&meta);
        let size = meta.len() as i64;
        let file_key = format!("agy:{}:{}", session_id, path.to_string_lossy());
        active.insert(file_key.clone());

        let db_path = native_database_path(&path);
        let native_state_before = native_state_fingerprint(db_path.as_deref());
        if let Some((prev_mtime, prev_size)) =
            db.get_cursor_with_state(&file_key, &native_state_before)?
        {
            if prev_mtime == mtime_ns && prev_size == size {
                continue;
            }
        }

        let (native_steps, native_ok) = match db_path.as_deref() {
            Some(native_db) => match read_native_steps(native_db, &session_id) {
                Ok(steps) => {
                    let stable = native_state_fingerprint(Some(native_db)) == native_state_before;
                    if !stable {
                        tracing::debug!(
                            "Antigravity native DB changed while reading {:?}, will retry",
                            native_db
                        );
                    }
                    (steps, stable)
                }
                Err(err) => {
                    tracing::debug!(
                        "Could not read Antigravity native DB {:?}: {err}",
                        native_db
                    );
                    (HashMap::new(), false)
                }
            },
            None => (HashMap::new(), true),
        };
        let cursor_state = if native_ok {
            native_state_before.as_str()
        } else {
            "pending"
        };

        let transcript = path.extension().is_none_or(|ext| ext != "db").then_some(path.as_path());
        match parse_transcript_with_native(transcript, &native_steps) {
            Ok(rows) => {
                db.replace_agy_file_usage_with_state(
                    &file_key,
                    mtime_ns,
                    size,
                    cursor_state,
                    &rows,
                )?;
            }
            Err(err) => {
                tracing::warn!(
                    "Skipping unreadable Antigravity transcript {:?}: {err}",
                    path
                );
            }
        }
    }

    let records = db.load_agy_usage_for_files(Some(&active))?;
    let summary = summarize_records(&records, now);
    Ok((records, summary))
}

pub(crate) fn collect_transcript_files(roots: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut by_session = HashMap::new();
    for root in roots {
        let canonical_root = root.canonicalize().ok();
        for (id, path) in transcript_candidates(root) {
            if !path.is_file() {
                continue;
            }
            if let (Ok(cpath), Some(croot)) = (path.canonicalize(), canonical_root.as_ref()) {
                if !cpath.starts_with(croot) {
                    continue;
                }
            }
            // The CLI and desktop can keep copies of the same session.
            let Ok(meta) = path.metadata() else { continue };
            let stamp = (metadata_modified_nanos(&meta), meta.len());
            let entry = by_session
                .entry(id)
                .or_insert_with(|| (stamp, path.clone()));
            if stamp > entry.0 {
                *entry = (stamp, path);
            }
        }
    }
    // Also discover native-only conversations/*.db sessions that lack a transcript.
    for root in roots {
        if root.file_name().is_none_or(|name| name != "brain") {
            continue;
        }
        let Some(root_parent) = root.parent() else {
            continue;
        };
        let conv_dir = root_parent.join("conversations");
        let Ok(entries) = fs::read_dir(&conv_dir) else {
            continue;
        };
        let canonical_parent = root_parent.canonicalize().ok();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "db") || !path.is_file() {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !valid_session_id(stem) || by_session.contains_key(stem) {
                continue;
            }
            if let (Ok(cpath), Some(cparent)) = (path.canonicalize(), canonical_parent.as_ref()) {
                if !cpath.starts_with(cparent) {
                    continue;
                }
            }
            let Ok(meta) = path.metadata() else { continue };
            let stamp = (metadata_modified_nanos(&meta), meta.len());
            by_session.insert(stem.to_owned(), (stamp, path));
        }
    }
    by_session
        .into_iter()
        .map(|(id, (_, path))| (id, path))
        .collect()
}

fn transcript_candidates(root: &Path) -> impl Iterator<Item = (String, PathBuf)> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            if !entry.file_type().ok()?.is_dir() {
                return None;
            }
            let id = entry.file_name().into_string().ok()?;
            valid_session_id(&id).then(|| {
                (
                    id,
                    entry
                        .path()
                        .join(".system_generated/logs/transcript_full.jsonl"),
                )
            })
        })
}

fn valid_session_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn is_uuid_like(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    bytes.iter().enumerate().all(|(i, b)| {
        if matches!(i, 8 | 13 | 18 | 23) {
            *b == b'-'
        } else {
            b.is_ascii_hexdigit()
        }
    })
}

fn metadata_modified_nanos(metadata: &fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

fn native_database_path(path: &Path) -> Option<PathBuf> {
    if path.extension().is_some_and(|ext| ext == "db") {
        if !path.is_file() {
            return None;
        }
        if let Some(root) = path.parent().and_then(Path::parent) {
            if let (Ok(cpath), Ok(croot)) = (path.canonicalize(), root.canonicalize()) {
                if !cpath.starts_with(croot) {
                    return None;
                }
            }
        }
        return Some(path.to_path_buf());
    }
    let session = path.parent()?.parent()?.parent()?;
    let brain = session.parent()?;
    if brain.file_name().is_none_or(|name| name != "brain") {
        return None;
    }
    let root = brain.parent()?;
    let id = session.file_name()?;
    let db_path = root.join("conversations").join(id).with_extension("db");
    if !db_path.is_file() {
        return None;
    }
    let croot = root.canonicalize().ok()?;
    let cdb = db_path.canonicalize().ok()?;
    cdb.starts_with(&croot).then_some(db_path)
}

fn native_state_fingerprint(db_path: Option<&Path>) -> String {
    let Some(path) = db_path else {
        return "none".to_owned();
    };
    let sig = |target: &Path| -> (i64, u64) {
        fs::metadata(target)
            .map(|meta| (metadata_modified_nanos(&meta), meta.len()))
            .unwrap_or((0, 0))
    };
    let (db_mtime, db_len) = sig(path);
    let mut wal_os = path.as_os_str().to_os_string();
    wal_os.push("-wal");
    let (wal_mtime, wal_len) = sig(Path::new(&wal_os));
    format!("{db_mtime}:{db_len}:{wal_mtime}:{wal_len}")
}

#[derive(Debug, Clone)]
struct NativeStep {
    created: Option<DateTime<Utc>>,
    step_type: i64,
    input: u64,
    cached_input: u64,
    output: u64,
    reasoning: u64,
    total: u64,
    model: Option<String>,
    is_foreign: bool,
}

enum WireValue<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Skip,
}

fn read_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut value = 0_u64;
    let mut shift = 0_u32;
    for i in 0..10 {
        let &byte = buf.get(*pos)?;
        *pos += 1;
        if i == 9 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
    }
    None
}

fn next_field<'a>(buf: &'a [u8], pos: &mut usize) -> Option<(u32, WireValue<'a>)> {
    if *pos >= buf.len() {
        return None;
    }
    let tag = read_varint(buf, pos)?;
    let field = u32::try_from(tag >> 3).ok()?;
    if field == 0 {
        return None;
    }
    let wire = tag & 7;
    let val = match wire {
        0 => WireValue::Varint(read_varint(buf, pos)?),
        1 => {
            *pos = pos.checked_add(8)?;
            if *pos > buf.len() {
                return None;
            }
            WireValue::Skip
        }
        2 => {
            let len = usize::try_from(read_varint(buf, pos)?).ok()?;
            let end = pos.checked_add(len)?;
            let slice = buf.get(*pos..end)?;
            *pos = end;
            WireValue::Bytes(slice)
        }
        5 => {
            *pos = pos.checked_add(4)?;
            if *pos > buf.len() {
                return None;
            }
            WireValue::Skip
        }
        _ => return None,
    };
    Some((field, val))
}

fn decode_timestamp(buf: &[u8]) -> Option<DateTime<Utc>> {
    let mut pos = 0;
    let mut seconds = 0_u64;
    let mut nanos = 0_u64;
    while let Some((field, val)) = next_field(buf, &mut pos) {
        if let WireValue::Varint(v) = val {
            match field {
                1 => seconds = v,
                2 => nanos = v,
                _ => {}
            }
        }
    }
    if seconds == 0 {
        return None;
    }
    let secs = i64::try_from(seconds).ok()?;
    let ns = u32::try_from(nanos).unwrap_or(0).min(999_999_999);
    DateTime::from_timestamp(secs, ns)
}

#[derive(Default)]
struct DecodedStepMeta {
    created: Option<DateTime<Utc>>,
    fresh_input: u64,
    billed_output: u64,
    cache_write: u64,
    cache_read: u64,
    thinking: u64,
    response_output: Option<u64>,
    has_generation: bool,
    gen_index: u64,
    source_session: String,
}

fn decode_step_metadata(buf: &[u8]) -> DecodedStepMeta {
    let mut meta = DecodedStepMeta::default();
    let mut pos = 0;
    while let Some((field, val)) = next_field(buf, &mut pos) {
        let WireValue::Bytes(slice) = val else {
            continue;
        };
        match field {
            1 => {
                meta.created = decode_timestamp(slice);
            }
            9 => {
                let mut upos = 0;
                while let Some((ufield, uval)) = next_field(slice, &mut upos) {
                    if let WireValue::Varint(v) = uval {
                        match ufield {
                            2 => meta.fresh_input = v,
                            3 => meta.billed_output = v,
                            4 => meta.cache_write = v,
                            5 => meta.cache_read = v,
                            9 => meta.thinking = v,
                            10 => meta.response_output = Some(v),
                            _ => {}
                        }
                    }
                }
            }
            20 => {
                meta.has_generation = true;
                let mut gpos = 0;
                while let Some((gfield, gval)) = next_field(slice, &mut gpos) {
                    match (gfield, gval) {
                        (3, WireValue::Varint(v)) => meta.gen_index = v,
                        (4, WireValue::Bytes(s)) => {
                            if let Ok(text) = std::str::from_utf8(s) {
                                meta.source_session = text.to_owned();
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    meta
}

fn decode_generation_model(buf: &[u8]) -> Option<String> {
    let mut pos = 0;
    let mut f19: Option<&str> = None;
    let mut f21: Option<&str> = None;
    while let Some((field, val)) = next_field(buf, &mut pos) {
        if field != 1 {
            continue;
        }
        let WireValue::Bytes(resp) = val else {
            continue;
        };
        let mut rpos = 0;
        while let Some((rfield, rval)) = next_field(resp, &mut rpos) {
            if let WireValue::Bytes(s) = rval {
                if let Ok(text) = std::str::from_utf8(s) {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("unknown") {
                        match rfield {
                            19 => f19 = Some(trimmed),
                            21 => f21 = Some(trimmed),
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    let orchestrator_role = f19.and_then(|base| match base.to_ascii_lowercase().as_str() {
        "gemini-pro-orchestrator" => Some("gemini-4-carbon"),
        "gemini-pro-orchestrator-argon" | "gemini-pro-orchestrator-g1-pro" => {
            Some("gemini-4-argon")
        }
        "gemini-pro-orchestrator-neon" => Some("gemini-4-neon"),
        "gemini-flash-worker-agy" => Some("gemini-4-hydrogen"),
        _ => None,
    });

    let chosen = if let Some(role) = orchestrator_role {
        f21.filter(|tiered| !is_unresolved_agy_model(tiered))
            .unwrap_or(role)
    } else {
        f19.or(f21)?
    };
    Some(canonical_agy_model(&model_id_of(chosen)))
}

fn is_schema_gap(error: &rusqlite::Error) -> bool {
    let msg = error.to_string();
    msg.contains("no such table") || msg.contains("no such column")
}

fn read_native_steps(path: &Path, session_id: &str) -> rusqlite::Result<HashMap<u64, NativeStep>> {
    let mut conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_millis(50))?;
    let tx = conn.transaction()?;

    let mut gen_models = HashMap::new();
    match tx.prepare("SELECT idx, data FROM gen_metadata") {
        Ok(mut stmt) => {
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let idx: i64 = row.get(0)?;
                let data: Option<Vec<u8>> = row.get(1)?;
                if let (Ok(u_idx), Some(bytes)) = (u64::try_from(idx), data.as_deref()) {
                    if let Some(model) = decode_generation_model(bytes) {
                        gen_models.insert(u_idx, model);
                    }
                }
            }
        }
        Err(err) if is_schema_gap(&err) => {}
        Err(err) => return Err(err),
    }

    let mut step_stmt = match tx.prepare(
        "SELECT idx, step_type, metadata FROM steps
         WHERE step_type IN (15, 23) AND status IN (3, 5, 6, 7)",
    ) {
        Ok(stmt) => stmt,
        Err(err) if is_schema_gap(&err) => return Ok(HashMap::new()),
        Err(err) => return Err(err),
    };

    let mut out = HashMap::new();
    let mut rows = step_stmt.query([])?;
    while let Some(row) = rows.next()? {
        let idx: i64 = row.get(0)?;
        let Ok(step_idx) = u64::try_from(idx) else {
            continue;
        };
        let step_type: i64 = row.get(1)?;
        let meta_blob: Option<Vec<u8>> = row.get(2)?;
        let Some(blob) = meta_blob.as_deref() else {
            continue;
        };
        let decoded = decode_step_metadata(blob);
        let input = decoded
            .fresh_input
            .saturating_add(decoded.cache_read)
            .saturating_add(decoded.cache_write);
        let output = decoded
            .response_output
            .map_or(decoded.billed_output, |visible| {
                visible.saturating_add(decoded.thinking)
            });
        let reasoning = decoded.thinking.min(output);
        let total = input.saturating_add(output);
        let is_foreign = decoded.has_generation
            && is_uuid_like(&decoded.source_session)
            && !decoded.source_session.eq_ignore_ascii_case(session_id);
        let model = decoded
            .has_generation
            .then(|| gen_models.get(&decoded.gen_index).cloned())
            .flatten();

        if total == 0 && !is_foreign && model.is_none() {
            continue;
        }
        out.insert(
            step_idx,
            NativeStep {
                created: decoded.created,
                step_type,
                input,
                cached_input: decoded.cache_read,
                output,
                reasoning,
                total,
                model,
                is_foreign,
            },
        );
    }
    Ok(out)
}

/// A retry or a rewind can reuse step_index with a different creation time.
/// Keep only the last metered version of a single step, never its message body.
pub fn parse_transcript_file(path: &Path) -> anyhow::Result<Vec<UsageRecord>> {
    let session_id = if path.extension().is_some_and(|ext| ext == "db") {
        path.file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_owned)
    } else {
        path.parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .map(str::to_owned)
    };
    let native_steps = match (native_database_path(path), session_id.as_deref()) {
        (Some(db_path), Some(sid)) => read_native_steps(&db_path, sid).unwrap_or_default(),
        _ => HashMap::new(),
    };
    let transcript = path.extension().is_none_or(|ext| ext != "db").then_some(path);
    parse_transcript_with_native(transcript, &native_steps)
}

fn parse_transcript_with_native(
    transcript: Option<&Path>,
    native_steps: &HashMap<u64, NativeStep>,
) -> anyhow::Result<Vec<UsageRecord>> {
    let mut steps = HashMap::new();
    let mut counted_steps = HashSet::new();

    if let Some(path) = transcript {
        let reader = BufReader::new(File::open(path)?);
        let mut current_model = None;

        for line in reader.lines() {
            let line = line?;
            let Ok(row) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let kind = row["type"].as_str().unwrap_or_default();
            if kind == "USER_INPUT" {
                if let Some(model) = row["content"].as_str().and_then(model_from_settings_change) {
                    current_model = Some(model);
                }
                continue;
            }
            if !matches!(kind, "PLANNER_RESPONSE" | "CHECKPOINT")
                || !matches!(
                    row["status"].as_str(),
                    Some("DONE" | "ERROR" | "CANCELED" | "CANCELLED")
                )
            {
                continue;
            }
            let Some(step) = row["step_index"].as_u64() else {
                continue;
            };
            let Some(created) = parse_timestamp(&row["created_at"]) else {
                continue;
            };
            let fresh = row["input_tokens"].as_u64().unwrap_or(0);
            let cached = row["cache_read_tokens"].as_u64().unwrap_or(0);
            let write = row["cache_write_tokens"].as_u64().unwrap_or(0);
            let output = row["output_tokens"].as_u64().unwrap_or(0);
            // Antigravity reports fresh, cache-read and cache-write input separately.
            // Thinking is a subset of output. Only use reported terminal usage.
            let input = fresh.saturating_add(cached).saturating_add(write);
            let total = input.saturating_add(output);
            if total == 0 {
                continue;
            }

            let native = native_steps.get(&step);
            let time_matches = native.is_some_and(|n| {
                n.created
                    .is_none_or(|nc| (created - nc).num_seconds().abs() <= 5)
            });
            if let Some(n) = native {
                if n.is_foreign && time_matches {
                    counted_steps.insert(step);
                    continue;
                }
            }

            let row_thinking = row["thinking_tokens"].as_u64().unwrap_or(0);
            let reasoning = if row_thinking > 0 {
                row_thinking
            } else if let Some(n) = native {
                if time_matches || n.output == output {
                    n.reasoning
                } else {
                    0
                }
            } else {
                0
            }
            .min(output);

            let recorded = known_model(&row);
            let native_model = native
                .filter(|_| time_matches)
                .and_then(|n| n.model.as_deref());
            // A system checkpoint can use a different model than the planner.
            let model = if let Some(m) = recorded.filter(|m| !is_unresolved_agy_model(m)) {
                canonical_agy_model(&model_id_of(m))
            } else if let Some(nm) = native_model {
                nm.to_owned()
            } else if kind == "CHECKPOINT" {
                "agy-checkpoint".to_owned()
            } else if let Some(m) = recorded {
                canonical_agy_model(&model_id_of(m))
            } else if let Some(cm) = current_model.as_deref() {
                canonical_agy_model(&model_id_of(cm))
            } else {
                "unknown".to_owned()
            };

            counted_steps.insert(step);
            steps.insert(
                (step, created),
                UsageRecord {
                    date: created.with_timezone(&Local).date_naive().to_string(),
                    utc_date: created.date_naive().to_string(),
                    tool: ToolKind::Antigravity,
                    model,
                    pricing_tier: String::new(),
                    input,
                    cached_input: cached,
                    output,
                    reasoning,
                    total,
                },
            );
        }
    }

    // Recover native-only or pre-export 0-token steps without overwriting transcript entries.
    for (&step_idx, native) in native_steps {
        if native.is_foreign || native.total == 0 || counted_steps.contains(&step_idx) {
            continue;
        }
        let Some(created) = native.created else {
            continue;
        };
        let model = native.model.clone().unwrap_or_else(|| {
            if native.step_type == 23 {
                "agy-checkpoint".to_owned()
            } else {
                "unknown".to_owned()
            }
        });
        steps.entry((step_idx, created)).or_insert(UsageRecord {
            date: created.with_timezone(&Local).date_naive().to_string(),
            utc_date: created.date_naive().to_string(),
            tool: ToolKind::Antigravity,
            model,
            pricing_tier: String::new(),
            input: native.input,
            cached_input: native.cached_input,
            output: native.output,
            reasoning: native.reasoning,
            total: native.total,
        });
    }

    Ok(group_usage(steps.into_values()))
}

fn known_model(row: &Value) -> Option<&str> {
    row["model"]
        .as_str()
        .filter(|m| !m.trim().is_empty() && !m.eq_ignore_ascii_case("unknown"))
}

fn model_id_of(display: &str) -> String {
    let trimmed = display.trim();
    if !trimmed.contains(' ') {
        return trimmed.to_string();
    }
    trimmed
        .to_ascii_lowercase()
        .replace(" (", "-")
        .replace(['(', ')'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

fn is_unresolved_agy_model(model: &str) -> bool {
    let id = model_id_of(model).to_ascii_lowercase();
    id.is_empty()
        || id == "unknown"
        || id == "gemini-flash"
        || id == "gemini-flash-worker-agy"
        || id.starts_with("orchestrator-")
        || id.starts_with("gemini-pro-orchestrator")
}

fn replace_model_prefix(id: &str, from: &str, to: &str) -> Option<String> {
    if id == from {
        Some(to.to_owned())
    } else {
        id.strip_prefix(from)
            .filter(|rest| rest.starts_with('-'))
            .map(|rest| format!("{to}{rest}"))
    }
}

fn canonical_agy_model(raw: &str) -> String {
    let id = raw.trim().to_ascii_lowercase();
    match id.as_str() {
        "orchestrator-carbon" | "gemini-pro-orchestrator" => return "gemini-4-carbon".to_owned(),
        "orchestrator-argon" | "gemini-pro-orchestrator-argon" | "gemini-pro-orchestrator-g1-pro" => {
            return "gemini-4-argon".to_owned();
        }
        "orchestrator-neon" | "gemini-pro-orchestrator-neon" => return "gemini-4-neon".to_owned(),
        "gemini-flash-worker-agy" => return "gemini-4-hydrogen".to_owned(),
        _ => {}
    }
    for (from, to) in [
        ("gemini-4-helium", "gemini-helium"),
        ("gemini-neon", "gemini-4-neon"),
        ("gemini-carbon", "gemini-4-carbon"),
        ("gemini-argon", "gemini-4-argon"),
        ("gemini-hydrogen", "gemini-4-hydrogen"),
        ("gemini-4-argon-trial", "gemini-4-argon"),
        ("gemini-4-argon-g", "gemini-4-argon"),
    ] {
        if let Some(mapped) = replace_model_prefix(&id, from, to) {
            return mapped;
        }
    }
    id
}

fn model_from_settings_change(content: &str) -> Option<String> {
    let start = content.find("Model Selection")?;
    let rest = &content[start..];
    let to = rest.find(" to ")? + 4;
    let tail = &rest[to..];
    let end = tail
        .find(". ")
        .or_else(|| tail.find('\n'))
        .or_else(|| tail.find('`'))
        .unwrap_or(tail.len());
    let model = tail[..end].trim().trim_matches('.').trim();
    if model.is_empty() || model.eq_ignore_ascii_case("none") {
        None
    } else {
        Some(model.to_string())
    }
}

pub(crate) fn parse_timestamp(value: &Value) -> Option<DateTime<Utc>> {
    if let Some(raw) = value.as_str() {
        return raw.parse().ok();
    }
    let n = value.as_i64()?;
    let ms = if n > 1_000_000_000_000 {
        n
    } else {
        n.checked_mul(1000)?
    };
    Utc.timestamp_millis_opt(ms).single()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn latest_mtime_uses_metadata_across_brain_roots() {
        let dir = tempdir().unwrap();
        let roots = [dir.path().join("cli"), dir.path().join("desktop")];
        assert_eq!(latest_agy_transcript_mtime(&roots), None);

        let base = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        for (index, root) in roots.iter().enumerate() {
            let logs = root.join("same-session/.system_generated/logs");
            fs::create_dir_all(&logs).unwrap();
            let transcript = logs.join("transcript_full.jsonl");
            fs::write(&transcript, "not valid JSON").unwrap();
            let modified = base + std::time::Duration::from_secs(index as u64);
            File::options()
                .write(true)
                .open(transcript)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(modified))
                .unwrap();
        }
        assert_eq!(
            latest_agy_transcript_mtime(&roots),
            Some(DateTime::<Utc>::from(
                base + std::time::Duration::from_secs(1)
            ))
        );
    }

    #[test]
    fn preserves_metered_retries_checkpoints_and_interrupted_steps() {
        let tmp = tempdir().unwrap();
        let path = tmp.path().join("transcript_full.jsonl");
        let step = |n, time, kind, status, input| {
            json!({
                "step_index": n, "created_at":time, "type":kind, "status":status,
                "input_tokens":input, "cache_read_tokens":20, "output_tokens":10,
                "thinking_tokens":3,
            })
        };
        let t1 = "2026-12-17T10:00:00Z";
        let t2 = "2026-12-17T10:05:00Z";
        let data = [
            json!({"type":"USER_INPUT","content":"Model Selection from None to Gemini 4 Neon (High)."}),
            step(1, t1, "PLANNER_RESPONSE", "ACTIVE", 700),
            step(1, t1, "PLANNER_RESPONSE", "DONE", 50),
            step(1, t1, "PLANNER_RESPONSE", "DONE", 60),
            step(1, t2, "PLANNER_RESPONSE", "ERROR", 10),
            step(2, t2, "PLANNER_RESPONSE", "CANCELED", 20),
            step(3, t2, "CHECKPOINT", "DONE", 100),
            step(4, t2, "PLANNER_RESPONSE", "RUNNING", 800),
            step(5, "invalid", "PLANNER_RESPONSE", "DONE", 900),
        ];
        fs::write(
            &path,
            data.iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        let rows = parse_transcript_file(&path).unwrap();
        let planner = rows
            .iter()
            .find(|r| r.model == "gemini-4-neon-high")
            .unwrap();
        assert_eq!(
            (
                planner.input,
                planner.cached_input,
                planner.output,
                planner.reasoning,
                planner.total
            ),
            (150, 60, 30, 9, 180)
        );
        let checkpoint = rows.iter().find(|r| r.model == "agy-checkpoint").unwrap();
        assert_eq!(checkpoint.total, 130);
        assert_eq!(checkpoint.utc_date, "2026-12-17");
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn newer_client_copy_replaces_stale_usage_instead_of_adding_to_it() {
        let tmp = tempdir().unwrap();
        let mut db = DuetDb::open_in_memory().unwrap();
        let now = Utc::now();
        let roots = [tmp.path().join("cli"), tmp.path().join("desktop")];
        for (index, root) in roots.iter().enumerate() {
            let logs = root.join("same-id/.system_generated/logs");
            fs::create_dir_all(&logs).unwrap();
            let path = logs.join("transcript_full.jsonl");
            fs::write(
                &path,
                json!({"type":"PLANNER_RESPONSE","status":"DONE",
                "created_at":now,"step_index":1,"input_tokens":100+index})
                .to_string(),
            )
            .unwrap();
            let time = SystemTime::UNIX_EPOCH
                + std::time::Duration::from_secs(1_700_000_000 + index as u64);
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(time))
                .unwrap();
            let (_, summary) = load_agy_usage_from_roots(&mut db, &roots, now).unwrap();
            assert_eq!(summary.today_tokens, 100 + index as u64);
        }
    }

    #[test]
    fn parses_transcript_incremental_and_recomputes_on_change() {
        let tmp = tempdir().unwrap();
        let brain = tmp.path().join("antigravity").join("brain");
        let logs_dir = brain
            .join("session-1111")
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&logs_dir).unwrap();
        let transcript = logs_dir.join("transcript_full.jsonl");

        let now = Utc::now();
        let ts = now.to_rfc3339();
        let initial = [
            json!({"step_index": 0, "type": "USER_INPUT", "content": "The user changed setting Model Selection from None to Gemini 4 Neon (High)."}),
            json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "ACTIVE", "created_at": ts, "input_tokens": 10, "output_tokens": 2}),
            json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": ts, "model": "gemini-4-neon-xhigh", "input_tokens": 1000, "cache_read_tokens": 500, "output_tokens": 200, "thinking_tokens": 50}),
            json!({"step_index": 2, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": ts, "input_tokens": 300, "cache_read_tokens": 0, "output_tokens": 100}),
        ];
        fs::write(
            &transcript,
            initial
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();

        let mut db = DuetDb::open_in_memory().unwrap();
        let (records, summary) = load_agy_usage_from_roots(&mut db, &[brain.clone()], now).unwrap();
        assert_eq!(records.len(), 2);
        // step 1 (1700) + step 2 (400) merge into base model `gemini-4-neon`
        assert_eq!(summary.today_tokens, 2100);
        assert_eq!(summary.by_model.len(), 1);
        assert_eq!(summary.by_model[0].model, "gemini-4-neon");
        assert_eq!(summary.by_model[0].total, 2100);

        // Append another step (file size changes) -> cursor invalidates and updates total cleanly
        let appended = format!(
            "{}\n{}\n",
            fs::read_to_string(&transcript).unwrap(),
            json!({"step_index": 3, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": ts, "model": "gemini-4-neon-xhigh", "input_tokens": 100, "cache_read_tokens": 0, "output_tokens": 50})
        );
        fs::write(&transcript, appended).unwrap();

        let (_, summary2) = load_agy_usage_from_roots(&mut db, &[brain], now).unwrap();
        assert_eq!(summary2.today_tokens, 2250);
    }

    fn push_varint(out: &mut Vec<u8>, mut val: u64) {
        loop {
            let mut byte = (val & 0x7f) as u8;
            val >>= 7;
            if val != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if val == 0 {
                break;
            }
        }
    }

    fn pb_varint(out: &mut Vec<u8>, field: u32, val: u64) {
        push_varint(out, u64::from(field) << 3);
        push_varint(out, val);
    }

    fn pb_bytes(out: &mut Vec<u8>, field: u32, data: &[u8]) {
        push_varint(out, (u64::from(field) << 3) | 2);
        push_varint(out, data.len() as u64);
        out.extend_from_slice(data);
    }

    fn pb_str(out: &mut Vec<u8>, field: u32, s: &str) {
        pb_bytes(out, field, s.as_bytes());
    }

    fn encode_step_meta(
        created_secs: u64,
        usage: Option<(u64, u64, u64, u64, u64, Option<u64>)>,
        generation: Option<(u64, &str)>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let mut ts = Vec::new();
        pb_varint(&mut ts, 1, created_secs);
        pb_bytes(&mut out, 1, &ts);
        if let Some((fresh, billed_out, cache_write, cache_read, thinking, resp_out)) = usage {
            let mut u = Vec::new();
            pb_varint(&mut u, 2, fresh);
            pb_varint(&mut u, 3, billed_out);
            pb_varint(&mut u, 4, cache_write);
            pb_varint(&mut u, 5, cache_read);
            pb_varint(&mut u, 9, thinking);
            if let Some(ro) = resp_out {
                pb_varint(&mut u, 10, ro);
            }
            pb_bytes(&mut out, 9, &u);
        }
        if let Some((gen_idx, src_session)) = generation {
            let mut g = Vec::new();
            if gen_idx != 0 {
                pb_varint(&mut g, 3, gen_idx);
            }
            if !src_session.is_empty() {
                pb_str(&mut g, 4, src_session);
            }
            pb_bytes(&mut out, 20, &g);
        }
        out
    }

    fn encode_gen_meta(f19: Option<&str>, f21: Option<&str>) -> Vec<u8> {
        let mut resp = Vec::new();
        if let Some(s) = f19 {
            pb_str(&mut resp, 19, s);
        }
        if let Some(s) = f21 {
            pb_str(&mut resp, 21, s);
        }
        let mut out = Vec::new();
        pb_bytes(&mut out, 1, &resp);
        out
    }

    fn create_native_db(path: &Path) -> Connection {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER, status INTEGER, metadata BLOB);
             CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn canonicalizes_agy_aliases_and_orchestrator_modes() {
        assert_eq!(canonical_agy_model("gemini-4-helium"), "gemini-helium");
        assert_eq!(canonical_agy_model("gemini-4-helium-high"), "gemini-helium-high");
        assert_eq!(canonical_agy_model("gemini-neon-xhigh"), "gemini-4-neon-xhigh");
        assert_eq!(canonical_agy_model("gemini-carbon-medium"), "gemini-4-carbon-medium");
        assert_eq!(canonical_agy_model("gemini-argon-high"), "gemini-4-argon-high");
        assert_eq!(canonical_agy_model("gemini-hydrogen-low"), "gemini-4-hydrogen-low");
        assert_eq!(canonical_agy_model("gemini-4-argon-trial"), "gemini-4-argon");
        assert_eq!(canonical_agy_model("gemini-4-argon-g"), "gemini-4-argon");
        assert_eq!(canonical_agy_model("orchestrator-neon"), "gemini-4-neon");
        assert_eq!(canonical_agy_model("gemini-pro-orchestrator"), "gemini-4-carbon");
        assert_eq!(canonical_agy_model("gemini-flash-worker-agy"), "gemini-4-hydrogen");
        assert_eq!(
            decode_generation_model(&encode_gen_meta(
                Some("gemini-pro-orchestrator-neon"),
                Some("Orchestrator (Neon)"),
            ))
            .as_deref(),
            Some("gemini-4-neon")
        );
        assert_eq!(
            decode_generation_model(&encode_gen_meta(
                Some("gemini-flash-worker-agy"),
                Some("Gemini 4 Hydrogen (High)"),
            ))
            .as_deref(),
            Some("gemini-4-hydrogen-high")
        );
        assert_eq!(
            decode_generation_model(&encode_gen_meta(Some("gemini-4-helium"), None)).as_deref(),
            Some("gemini-helium")
        );
    }

    #[test]
    fn supplements_thinking_models_forks_and_recovery_from_native_db() {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("antigravity");
        let brain = root.join("brain");
        let session_id = "00000000-0000-4000-8000-000000000001";
        let parent_id = "00000000-0000-4000-8000-000000000002";
        let logs_dir = brain.join(session_id).join(".system_generated/logs");
        fs::create_dir_all(&logs_dir).unwrap();
        let transcript = logs_dir.join("transcript_full.jsonl");
        let native_db = root.join("conversations").join(format!("{session_id}.db"));

        let base_ts = Utc::now();
        let secs = base_ts.timestamp() as u64;
        let ts = |delta: u64| DateTime::from_timestamp((secs + delta) as i64, 0).unwrap().to_rfc3339();

        // Step 1: foreign forked prefix (must be skipped)
        // Step 2: planner with thinking recovered from DB, output NOT double-counted
        // Step 3: checkpoint missing model -> resolves to gemini-4-helium -> gemini-helium
        // Step 4: subagent planner missing model -> resolves to gemini-4-argon-trial -> gemini-4-argon
        // Step 5: rewound step (same idx as step 6? no: two entries at step 5 with diff timestamps)
        // Step 6: pre-export 0-token transcript row -> recovered from DB
        // Step 7: native-only canceled step (status=6) -> recovered from DB
        let lines = [
            json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": ts(0), "model": "gemini-4-neon-high", "input_tokens": 500, "cache_read_tokens": 100, "output_tokens": 50}),
            json!({"step_index": 2, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": ts(10), "model": "gemini-4-neon-xhigh", "input_tokens": 1000, "cache_read_tokens": 200, "output_tokens": 100}),
            json!({"step_index": 3, "type": "CHECKPOINT", "status": "DONE", "created_at": ts(20), "input_tokens": 300, "cache_read_tokens": 50, "output_tokens": 40}),
            json!({"step_index": 4, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": ts(30), "input_tokens": 400, "cache_read_tokens": 0, "output_tokens": 60}),
            json!({"step_index": 5, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": ts(40), "model": "gemini-4-carbon-high", "input_tokens": 200, "cache_read_tokens": 0, "output_tokens": 30}),
            json!({"step_index": 5, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": ts(100), "model": "gemini-4-carbon-high", "input_tokens": 250, "cache_read_tokens": 0, "output_tokens": 35}),
            json!({"step_index": 6, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": ts(110), "input_tokens": 0, "output_tokens": 0}),
        ];
        fs::write(
            &transcript,
            lines.iter().map(Value::to_string).collect::<Vec<_>>().join("\n"),
        )
        .unwrap();

        let conn = create_native_db(&native_db);
        // gen 0: neon, gen 1: helium, gen 2: argon-trial, gen 3: carbon
        for (idx, f19, f21) in [
            (0_i64, "gemini-4-neon", Some("Gemini 4 Neon (XHigh)")),
            (1, "gemini-4-helium", Some("Gemini Helium (High)")),
            (2, "gemini-4-argon-trial", Some("Gemini 4 Argon (High)")),
            (3, "gemini-4-carbon", Some("Gemini 4 Carbon (High)")),
        ] {
            conn.execute(
                "INSERT INTO gen_metadata (idx, data) VALUES (?1, ?2)",
                rusqlite::params![idx, encode_gen_meta(Some(f19), f21)],
            )
            .unwrap();
        }
        let step_rows = [
            (1_i64, 15_i64, 3_i64, encode_step_meta(secs, Some((500, 50, 0, 100, 10, Some(40))), Some((0, parent_id)))),
            (2, 15, 3, encode_step_meta(secs + 10, Some((1000, 100, 0, 200, 37, Some(63))), Some((0, session_id)))),
            (3, 23, 3, encode_step_meta(secs + 20, Some((300, 40, 0, 50, 12, Some(28))), Some((1, session_id)))),
            (4, 15, 3, encode_step_meta(secs + 30, Some((400, 60, 0, 0, 15, Some(45))), Some((2, session_id)))),
            // Step 5 in DB matches only the NEWER timestamp (ts(100)) with thinking=11.
            (5, 15, 3, encode_step_meta(secs + 100, Some((250, 35, 0, 0, 11, Some(24))), Some((3, session_id)))),
            // Step 6 pre-export 0-token row recovered from DB.
            (6, 15, 3, encode_step_meta(secs + 110, Some((600, 20, 0, 100, 5, Some(15))), Some((0, session_id)))),
            // Step 7 native-only canceled row (status=6).
            (7, 15, 6, encode_step_meta(secs + 120, Some((700, 10, 0, 0, 4, Some(6))), Some((3, session_id)))),
        ];
        for (idx, stype, status, blob) in step_rows {
            conn.execute(
                "INSERT INTO steps (idx, step_type, status, metadata) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![idx, stype, status, blob],
            )
            .unwrap();
        }
        drop(conn);

        let mut db = DuetDb::open_in_memory().unwrap();
        let (records, _) = load_agy_usage_from_roots(&mut db, &[brain.clone()], base_ts).unwrap();

        let by_model = |name: &str| records.iter().find(|r| r.model == name);
        // Step 1 (foreign) excluded!
        assert!(by_model("gemini-4-neon-high").is_none());
        // Step 2: output=100 (NOT 137), reasoning=37
        let neon_xhigh = by_model("gemini-4-neon-xhigh").unwrap();
        assert_eq!((neon_xhigh.input, neon_xhigh.output, neon_xhigh.reasoning, neon_xhigh.total), (1200, 100, 37, 1300));
        // Step 3 (CHECKPOINT) -> gemini-helium
        let helium = by_model("gemini-helium").unwrap();
        assert_eq!((helium.input, helium.output, helium.reasoning, helium.total), (350, 40, 12, 390));
        // Step 4 (subagent) -> gemini-4-argon
        let argon = by_model("gemini-4-argon").unwrap();
        assert_eq!((argon.input, argon.output, argon.reasoning, argon.total), (400, 60, 15, 460));
        // Step 5 (both rewound branches preserved; ONLY newer branch gets thinking=11) + Step 7 (canceled native-only, thinking=4)
        let carbon = by_model("gemini-4-carbon-high").unwrap();
        assert_eq!((carbon.input, carbon.output, carbon.reasoning, carbon.total), (450, 65, 11, 515));
        let carbon_base = by_model("gemini-4-carbon").unwrap();
        assert_eq!((carbon_base.input, carbon_base.output, carbon_base.reasoning, carbon_base.total), (700, 10, 4, 710));
        // Step 6 (pre-export 0-token row recovered from DB) -> gemini-4-neon
        let neon_rec = by_model("gemini-4-neon").unwrap();
        assert_eq!((neon_rec.input, neon_rec.output, neon_rec.reasoning, neon_rec.total), (700, 20, 5, 720));

        // Now update native DB without touching transcript_full.jsonl -> cursor must invalidate!
        let conn = Connection::open(&native_db).unwrap();
        conn.execute(
            "INSERT INTO steps (idx, step_type, status, metadata) VALUES (8, 15, 3, ?1)",
            rusqlite::params![encode_step_meta(secs + 130, Some((1000, 50, 0, 0, 9, Some(41))), Some((1, session_id)))],
        )
        .unwrap();
        drop(conn);
        // Bump DB mtime by 2 seconds to ensure filesystem timestamp changes cleanly.
        let bumped = SystemTime::now() + Duration::from_secs(2);
        File::options()
            .write(true)
            .open(&native_db)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(bumped))
            .unwrap();

        let (records2, _) = load_agy_usage_from_roots(&mut db, &[brain], base_ts).unwrap();
        let helium2 = records2.iter().find(|r| r.model == "gemini-helium").unwrap();
        assert_eq!((helium2.total, helium2.reasoning), (1440, 21));
    }
}
