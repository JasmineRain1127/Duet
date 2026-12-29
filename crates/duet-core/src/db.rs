use std::collections::HashMap;
use std::path::Path;

use anyhow::bail;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

use crate::agy_identity::AgyLocalIdentity;
use crate::models::{AgyAccountSnapshot, CodexAccountInfo, QuotaWindow, ToolKind, UsageRecord};

pub const DEFAULT_PRIMARY_ACCOUNT_ID: &str = "primary";
pub const DEFAULT_SECONDARY_ACCOUNT_ID: &str = "secondary";

pub struct DuetDb {
    conn: Connection,
}

// Invalidate only derived usage data on parser upgrades or a change of local offset.
// A previous build writing the same database leaves the version at its default.
fn usage_version() -> String {
    format!("5:{}", chrono::Local::now().offset())
}

fn cursor_version(state: &str) -> String {
    if state.is_empty() {
        usage_version()
    } else {
        format!("{}:{state}", usage_version())
    }
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct CodexUsageKey {
    pub counter: u128,
    pub response: Option<u128>,
}

pub(crate) struct CodexArchiveCursor {
    pub stamp: (i64, i64),
    pub session_id: String,
    pub parent_id: Option<String>,
    pub keys: Vec<CodexUsageKey>,
}

pub(crate) struct CodexArchiveData {
    pub cursor: CodexArchiveCursor,
    pub rows: Vec<UsageRecord>,
    pub events: Vec<UsageRecord>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct IdentityReconcileResult {
    pub active_account_id: String,
    pub switched: bool,
    pub can_fetch_quota: bool,
}

/// Local only. In particular the opaque PINland identifier never goes to the UI.
struct AgyQuotaSlot {
    is_active: bool,
    binding: AgyLocalIdentity,
    updated_at: Option<DateTime<Utc>>,
    quotas: Vec<QuotaWindow>,
    pinland_scope: Option<String>,
}

impl AgyQuotaSlot {
    fn load(conn: &Connection, id: &str) -> anyhow::Result<Option<Self>> {
        Ok(conn
            .query_row(
                "SELECT bound_email, bound_scope, updated_at, payload_json, pinland_scope, is_active
                 FROM agy_accounts WHERE id = ?1",
                [id],
                |r| {
                    Ok(Self {
                        is_active: r.get(5)?,
                        binding: AgyLocalIdentity {
                            email: r.get(0)?,
                            user_scope: r.get(1)?,
                        },
                        updated_at: r.get(2)?,
                        quotas: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                        pinland_scope: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    // Manual checks store their start time on the account and completion on the rows.
    fn precedes(&self, at: DateTime<Utc>) -> bool {
        self.updated_at.is_none_or(|t| t < at) && self.quotas.iter().all(|q| q.fetched_at < at)
    }
}

impl DuetDb {
    /// A consistent read of the existing index, without creating or upgrading it.
    pub(crate) fn usage_reader(path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(std::time::Duration::from_millis(400))?;
        conn.execute_batch("BEGIN DEFERRED")?;
        Ok(Self { conn })
    }

    pub(crate) fn agy_session_totals(
        &self,
        from: &str,
        through: &str,
    ) -> anyhow::Result<Vec<(String, String, u64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT d.file_key, date, SUM(total)
             FROM agy_usage_daily d JOIN file_cursors f ON d.file_key = f.file_key
             WHERE date BETWEEN ?1 AND ?2
               AND (f.usage_version = ?3 OR instr(f.usage_version, ?3 || ':') = 1)
             GROUP BY d.file_key, date",
        )?;
        let rows = stmt.query_map(params![from, through, usage_version()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        let _ = conn.pragma_update(None, "synchronous", "NORMAL");
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> anyhow::Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> anyhow::Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        // Daily summaries split at both local and UTC midnight, and codex_archive_daily
        // also tracks pricing_tier. Rebuild derived tables when upgrading from older schemas.
        let mut migrate_v1 = Vec::new();
        for table in ["codex_archive_daily", "agy_usage_daily"] {
            let old_schema: bool = tx.query_row(
                "SELECT COUNT(*) > 0 AND COUNT(CASE WHEN name='utc_date' THEN 1 END) = 0
                 FROM pragma_table_info(?1)",
                [table],
                |row| row.get(0),
            )?;
            if old_schema {
                tx.execute_batch(&format!("ALTER TABLE {table} RENAME TO {table}_v1"))?;
                migrate_v1.push(table);
            }
        }
        let migrate_codex_v2: bool = tx.query_row(
            "SELECT COUNT(*) > 0
                    AND COUNT(CASE WHEN name='utc_date' THEN 1 END) > 0
                    AND COUNT(CASE WHEN name='pricing_tier' THEN 1 END) = 0
             FROM pragma_table_info('codex_archive_daily')",
            [],
            |row| row.get(0),
        )?;
        if migrate_codex_v2 {
            tx.execute_batch("ALTER TABLE codex_archive_daily RENAME TO codex_archive_daily_v2")?;
        }
        tx.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS file_cursors (
                file_key TEXT PRIMARY KEY,
                mtime_ns INTEGER NOT NULL,
                file_size INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS agy_usage_daily (
                file_key TEXT NOT NULL,
                date TEXT NOT NULL,
                model TEXT NOT NULL,
                input INTEGER NOT NULL,
                cached_input INTEGER NOT NULL,
                output INTEGER NOT NULL,
                reasoning INTEGER NOT NULL,
                total INTEGER NOT NULL,
                utc_date TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (file_key, date, model, utc_date)
            );

            CREATE TABLE IF NOT EXISTS codex_archive_files (
                root TEXT NOT NULL,
                path TEXT NOT NULL,
                mtime_nanos INTEGER NOT NULL,
                size INTEGER NOT NULL,
                session_id TEXT NOT NULL,
                parent_id TEXT,
                signatures BLOB NOT NULL,
                fork_events_json TEXT NOT NULL,
                PRIMARY KEY (root, path)
            );

            CREATE TABLE IF NOT EXISTS codex_archive_daily (
                root TEXT NOT NULL,
                path TEXT NOT NULL,
                date TEXT NOT NULL,
                model TEXT NOT NULL,
                input INTEGER NOT NULL,
                cached_input INTEGER NOT NULL,
                output INTEGER NOT NULL,
                reasoning INTEGER NOT NULL,
                total INTEGER NOT NULL,
                utc_date TEXT NOT NULL DEFAULT '',
                pricing_tier TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (root, path, date, model, utc_date, pricing_tier)
            );

            CREATE TABLE IF NOT EXISTS quota_cache (
                tool TEXT PRIMARY KEY,
                payload_json TEXT NOT NULL,
                fetched_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS app_kv (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS skill_translations (
                source_hash TEXT PRIMARY KEY,
                translated TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS alert_state (
                window_key TEXT PRIMARY KEY,
                last_resets_at TEXT NOT NULL,
                alerted_levels TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS agy_accounts (
                id TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                sort_order INTEGER NOT NULL DEFAULT 0,
                is_active INTEGER NOT NULL DEFAULT 0,
                payload_json TEXT NOT NULL DEFAULT '[]',
                updated_at TEXT,
                bound_email TEXT,
                bound_scope TEXT,
                pinland_scope TEXT,
                has_unrecorded_activity INTEGER NOT NULL DEFAULT 0
            );
            ",
        )?;
        for table in migrate_v1 {
            if table == "codex_archive_daily" {
                tx.execute_batch(
                    "INSERT INTO codex_archive_daily SELECT *, date, '' FROM codex_archive_daily_v1;
                     DROP TABLE codex_archive_daily_v1;",
                )?;
            } else {
                tx.execute_batch(&format!(
                    "INSERT INTO {table} SELECT *, date FROM {table}_v1;
                     DROP TABLE {table}_v1;"
                ))?;
            }
        }
        if migrate_codex_v2 {
            tx.execute_batch(
                "INSERT INTO codex_archive_daily SELECT *, '' FROM codex_archive_daily_v2;
                 DROP TABLE codex_archive_daily_v2;",
            )?;
        }
        for table in ["file_cursors", "codex_archive_files"] {
            let present: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name='usage_version')",
                [table],
                |row| row.get(0),
            )?;
            if !present {
                tx.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN usage_version TEXT NOT NULL DEFAULT ''"
                ))?;
            }
        }
        let columns = {
            let mut stmt = tx.prepare("PRAGMA table_info(agy_accounts)")?;
            let names = stmt.query_map([], |row| row.get::<_, String>(1))?;
            names.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (name, definition) in [
            ("bound_email", "TEXT"),
            ("bound_scope", "TEXT"),
            ("pinland_scope", "TEXT"),
            ("has_unrecorded_activity", "INTEGER NOT NULL DEFAULT 0"),
        ] {
            if !columns.iter().any(|column| column == name) {
                tx.execute_batch(&format!(
                    "ALTER TABLE agy_accounts ADD COLUMN {name} {definition}"
                ))?;
            }
        }
        tx.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS agy_pinland_scope
                          ON agy_accounts(pinland_scope) WHERE pinland_scope IS NOT NULL;")?;
        Self::ensure_default_agy_accounts_on(&tx)?;
        tx.commit()?;
        Ok(())
    }

    fn translation_key(text: &str) -> String {
        use sha2::{Digest, Sha256};
        let hash = Sha256::new()
            .chain_update(b"en-zh-Hans:v1\0")
            .chain_update(text.as_bytes())
            .finalize();
        format!("{hash:x}")
    }

    pub fn skill_translation(&self, text: &str) -> anyhow::Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT translated FROM skill_translations WHERE source_hash = ?1",
                [Self::translation_key(text)],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn cache_skill_translation(&self, text: &str, value: &str) -> anyhow::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO skill_translations (source_hash, translated) VALUES (?1, ?2)",
            params![Self::translation_key(text), value],
        )?;
        Ok(())
    }

    pub fn get_cursor(&self, file_key: &str) -> anyhow::Result<Option<(i64, i64)>> {
        self.get_cursor_with_state(file_key, "")
    }

    pub fn get_cursor_with_state(
        &self,
        file_key: &str,
        state: &str,
    ) -> anyhow::Result<Option<(i64, i64)>> {
        let row = self
            .conn
            .query_row(
                "SELECT mtime_ns, file_size FROM file_cursors WHERE file_key = ?1 AND usage_version = ?2",
                params![file_key, cursor_version(state)],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?;
        Ok(row)
    }

    pub fn replace_agy_file_usage(
        &mut self,
        file_key: &str,
        mtime_ns: i64,
        file_size: i64,
        rows: &[UsageRecord],
    ) -> anyhow::Result<()> {
        self.replace_agy_file_usage_with_state(file_key, mtime_ns, file_size, "", rows)
    }

    pub fn replace_agy_file_usage_with_state(
        &mut self,
        file_key: &str,
        mtime_ns: i64,
        file_size: i64,
        state: &str,
        rows: &[UsageRecord],
    ) -> anyhow::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM agy_usage_daily WHERE file_key = ?1",
            [file_key],
        )?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO agy_usage_daily
                    (file_key, date, model, input, cached_input, output, reasoning, total, utc_date)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for row in rows {
                stmt.execute(params![
                    file_key,
                    row.date,
                    row.model,
                    row.input as i64,
                    row.cached_input as i64,
                    row.output as i64,
                    row.reasoning as i64,
                    row.total as i64,
                    row.utc_date,
                ])?;
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO file_cursors (file_key, mtime_ns, file_size, usage_version)
             VALUES (?1, ?2, ?3, ?4)",
            params![file_key, mtime_ns, file_size, cursor_version(state)],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_all_agy_usage(&self) -> anyhow::Result<Vec<UsageRecord>> {
        self.load_agy_usage_for_files(None)
    }

    pub(crate) fn load_agy_usage_for_files(
        &self,
        active: Option<&std::collections::HashSet<String>>,
    ) -> anyhow::Result<Vec<UsageRecord>> {
        // Only include a selected file once, even if the same session was
        // moved between the CLI and desktop and both copies are cached.
        let mut stmt = self.conn.prepare(
            "SELECT date, model, input, cached_input, output, reasoning, total, file_key, utc_date
             FROM agy_usage_daily",
        )?;
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            if let Some(files) = active {
                if !files.contains(r.get_ref(7)?.as_str()?) {
                    continue;
                }
            }
            out.push(UsageRecord {
                date: r.get(0)?,
                tool: ToolKind::Antigravity,
                model: r.get(1)?,
                pricing_tier: String::new(),
                input: r.get(2)?,
                cached_input: r.get(3)?,
                output: r.get(4)?,
                reasoning: r.get(5)?,
                total: r.get(6)?,
                utc_date: r.get(8)?,
            });
        }
        Ok(crate::usage_agg::group_usage(out))
    }

    pub(crate) fn codex_archive_cursors(
        &self,
        root: &str,
    ) -> anyhow::Result<HashMap<String, CodexArchiveCursor>> {
        let mut stmt = self.conn.prepare(
            "SELECT path, mtime_nanos, size, session_id, parent_id, signatures
             FROM codex_archive_files WHERE root = ?1 AND usage_version = ?2",
        )?;
        let rows = stmt.query_map(params![root, usage_version()], |r| {
            let keys = serde_json::from_slice(r.get_ref(5)?.as_blob()?).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    5,
                    rusqlite::types::Type::Blob,
                    Box::new(e),
                )
            })?;
            Ok((
                r.get::<_, String>(0)?,
                CodexArchiveCursor {
                    stamp: (r.get(1)?, r.get(2)?),
                    session_id: r.get(3)?,
                    parent_id: r.get(4)?,
                    keys,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn replace_codex_archive(
        &mut self,
        root: &str,
        path: &str,
        archive: &CodexArchiveData,
    ) -> anyhow::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO codex_archive_files
                (root, path, mtime_nanos, size, session_id, parent_id, signatures, fork_events_json, usage_version)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                root,
                path,
                archive.cursor.stamp.0,
                archive.cursor.stamp.1,
                archive.cursor.session_id,
                archive.cursor.parent_id,
                serde_json::to_vec(&archive.cursor.keys)?,
                serde_json::to_string(&archive.events)?,
                usage_version(),
            ],
        )?;
        tx.execute(
            "DELETE FROM codex_archive_daily WHERE root = ?1 AND path = ?2",
            params![root, path],
        )?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO codex_archive_daily
                    (root, path, date, model, input, cached_input, output, reasoning, total, utc_date, pricing_tier)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for row in &archive.rows {
                insert.execute(params![
                    root,
                    path,
                    row.date,
                    row.model,
                    row.input,
                    row.cached_input,
                    row.output,
                    row.reasoning,
                    row.total,
                    row.utc_date,
                    row.pricing_tier,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn delete_codex_archive(&mut self, root: &str, path: &str) -> anyhow::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM codex_archive_daily WHERE root = ?1 AND path = ?2",
            params![root, path],
        )?;
        tx.execute(
            "DELETE FROM codex_archive_files WHERE root = ?1 AND path = ?2",
            params![root, path],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn codex_archive_daily(
        &self,
        root: &str,
    ) -> anyhow::Result<HashMap<String, Vec<UsageRecord>>> {
        let mut stmt = self.conn.prepare(
            "SELECT path, date, model, input, cached_input, output, reasoning, total, utc_date, pricing_tier
             FROM codex_archive_daily WHERE root = ?1",
        )?;
        let rows = stmt.query_map([root], |r| {
            Ok((
                r.get::<_, String>(0)?,
                UsageRecord {
                    tool: ToolKind::Codex,
                    date: r.get(1)?,
                    model: r.get(2)?,
                    input: r.get(3)?,
                    cached_input: r.get(4)?,
                    output: r.get(5)?,
                    reasoning: r.get(6)?,
                    total: r.get(7)?,
                    utc_date: r.get(8)?,
                    pricing_tier: r.get(9)?,
                },
            ))
        })?;
        let mut files: HashMap<_, Vec<_>> = HashMap::new();
        for row in rows {
            let (path, row) = row?;
            files.entry(path).or_default().push(row);
        }
        Ok(files)
    }

    pub(crate) fn codex_archive_events(
        &self,
        root: &str,
        path: &str,
    ) -> anyhow::Result<Vec<UsageRecord>> {
        let json: String = self.conn.query_row(
            "SELECT fork_events_json FROM codex_archive_files WHERE root = ?1 AND path = ?2",
            params![root, path],
            |r| r.get(0),
        )?;
        Ok(serde_json::from_str(&json)?)
    }

    pub(crate) fn load_quota_gate(
        &self,
        tool: ToolKind,
    ) -> anyhow::Result<crate::quota_sync::Gate> {
        let key = format!("quota_check:{}", tool.as_str());
        let raw = self
            .conn
            .query_row(
                "SELECT value_json FROM app_kv WHERE key = ?1",
                [&key],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(raw
            .map(|s| serde_json::from_str(&s))
            .transpose()?
            .unwrap_or_default())
    }

    pub(crate) fn update_quota_gate(
        &mut self,
        tool: ToolKind,
        update: impl FnOnce(&mut crate::quota_sync::Gate),
    ) -> anyhow::Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let key = format!("quota_check:{}", tool.as_str());
        let mut gate = self.load_quota_gate(tool)?;
        update(&mut gate);
        tx.execute(
            "INSERT OR REPLACE INTO app_kv (key,value_json,updated_at) VALUES (?1,?2,?3)",
            params![key, serde_json::to_string(&gate)?, Utc::now().to_rfc3339()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn save_codex_if_newer(
        &mut self,
        result: &crate::codex_quota::CodexQuotaResult,
        observed_at: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let current = self.load_quota_cache(ToolKind::Codex)?;
        let account = self.load_codex_account()?;
        if !crate::snapshot::codex_account_changed(result.account.as_ref(), account.as_ref())
            && current.iter().any(|q| q.fetched_at >= observed_at)
        {
            return Ok(false);
        }
        self.save_quota_cache(ToolKind::Codex, &result.windows, observed_at)?;
        if let Some(acc) = &result.account {
            self.save_codex_account(acc, observed_at)?;
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn save_quota_cache(
        &self,
        tool: ToolKind,
        windows: &[QuotaWindow],
        fetched_at: DateTime<Utc>,
    ) -> anyhow::Result<()> {
        let json = serde_json::to_string(windows)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO quota_cache (tool, payload_json, fetched_at)
             VALUES (?1, ?2, ?3)",
            params![tool.as_str(), json, fetched_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn load_quota_cache(&self, tool: ToolKind) -> anyhow::Result<Vec<QuotaWindow>> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT payload_json FROM quota_cache WHERE tool = ?1",
                [tool.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        let Some(json) = json else {
            return Ok(Vec::new());
        };
        Ok(serde_json::from_str(&json).unwrap_or_default())
    }

    pub(crate) fn load_codex_profile(
        &self,
        scope: &str,
    ) -> anyhow::Result<crate::codex_profile::ProfileCache> {
        let key = format!("codex_profile_v1:{scope}");
        let raw = self.conn.query_row(
            "SELECT value_json FROM app_kv WHERE key = ?1",
            [key],
            |row| row.get::<_, String>(0),
        ).optional()?;
        Ok(raw.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
    }

    pub(crate) fn save_codex_profile(
        &self,
        scope: &str,
        cache: &crate::codex_profile::ProfileCache,
    ) -> anyhow::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, value_json, updated_at) VALUES (?1, ?2, ?3)",
            params![
                format!("codex_profile_v1:{scope}"),
                serde_json::to_string(cache)?,
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn save_codex_account(
        &self,
        info: &CodexAccountInfo,
        updated_at: DateTime<Utc>,
    ) -> anyhow::Result<()> {
        let json = serde_json::to_string(info)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, value_json, updated_at)
             VALUES ('codex_account', ?1, ?2)",
            params![json, updated_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn load_codex_account(&self) -> anyhow::Result<Option<CodexAccountInfo>> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT value_json FROM app_kv WHERE key = 'codex_account'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let Some(json) = json else {
            return Ok(None);
        };
        Ok(serde_json::from_str(&json).ok())
    }

    const RESET_CYCLE_JITTER_SECS: i64 = 15 * 60;

    fn is_same_reset_cycle(prev: &str, next: &str) -> bool {
        if prev == next {
            return true;
        }
        let (Ok(prev_dt), Ok(next_dt)) = (
            DateTime::parse_from_rfc3339(prev),
            DateTime::parse_from_rfc3339(next),
        ) else {
            return false;
        };
        (prev_dt.with_timezone(&Utc) - next_dt.with_timezone(&Utc))
            .num_seconds()
            .abs()
            <= Self::RESET_CYCLE_JITTER_SECS
    }

    /// Checks whether a threshold alert should fire for `(window_key, resets_at, level)`.
    /// Returns `true` if newly recorded (caller should send notification), `false` if already sent.
    pub fn mark_alert_if_new(
        &self,
        window_key: &str,
        resets_at_key: &str,
        level_key: &str,
    ) -> anyhow::Result<bool> {
        let existing: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT last_resets_at, alerted_levels FROM alert_state WHERE window_key = ?1",
                [window_key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let (stored_reset, mut levels): (&str, Vec<String>) = match existing.as_ref() {
            Some((prev_reset, prev_levels)) if Self::is_same_reset_cycle(prev_reset, resets_at_key) => (
                prev_reset.as_str(),
                prev_levels
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect(),
            ),
            _ => (resets_at_key, Vec::new()),
        };

        if levels.iter().any(|l| l == level_key) {
            return Ok(false);
        }
        levels.push(level_key.to_string());
        let joined = levels.join(",");

        self.conn.execute(
            "INSERT OR REPLACE INTO alert_state (window_key, last_resets_at, alerted_levels)
             VALUES (?1, ?2, ?3)",
            params![window_key, stored_reset, joined],
        )?;
        Ok(true)
    }

    pub fn load_latest_quota_fetched_at(&self) -> anyhow::Result<Option<DateTime<Utc>>> {
        let mut stmt = self.conn.prepare("SELECT fetched_at FROM quota_cache")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut latest: Option<DateTime<Utc>> = None;
        for row in rows {
            let raw = row?;
            if let Ok(dt) = DateTime::parse_from_rfc3339(&raw) {
                let utc = dt.with_timezone(&Utc);
                if latest.map(|cur| utc > cur).unwrap_or(true) {
                    latest = Some(utc);
                }
            }
        }
        Ok(latest)
    }

    pub fn ensure_default_agy_accounts(&self) -> anyhow::Result<()> {
        Self::ensure_default_agy_accounts_on(&self.conn)
    }

    fn ensure_default_agy_accounts_on(conn: &Connection) -> anyhow::Result<()> {
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM agy_accounts", [], |r| r.get(0))?;
        if count == 0 {
            let existing_agy: Option<(String, String)> = conn
                .query_row(
                    "SELECT payload_json, fetched_at FROM quota_cache WHERE tool = ?1",
                    [ToolKind::Antigravity.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;

            let (primary_payload, primary_updated) = match existing_agy {
                Some((payload, fetched)) => (payload, Some(fetched)),
                None => ("[]".to_string(), None),
            };

            conn.execute(
                "INSERT INTO agy_accounts (id, label, sort_order, is_active, payload_json, updated_at)
                 VALUES (?1, ?2, 0, 1, ?3, ?4)",
                params![
                    DEFAULT_PRIMARY_ACCOUNT_ID,
                    "主账号",
                    primary_payload,
                    primary_updated
                ],
            )?;
            conn.execute(
                "INSERT INTO agy_accounts (id, label, sort_order, is_active, payload_json, updated_at)
                 VALUES (?1, ?2, 1, 0, '[]', NULL)",
                params![DEFAULT_SECONDARY_ACCOUNT_ID, "备用账号"],
            )?;
            return Ok(());
        }

        let active_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM agy_accounts WHERE is_active = 1",
            [],
            |r| r.get(0),
        )?;
        if active_count == 0 {
            if let Some(first_id) = conn
                .query_row(
                    "SELECT id FROM agy_accounts ORDER BY sort_order ASC, id ASC LIMIT 1",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                conn.execute(
                    "UPDATE agy_accounts SET is_active = 1 WHERE id = ?1",
                    [first_id],
                )?;
            }
        }
        Ok(())
    }

    pub fn list_agy_accounts(&self) -> anyhow::Result<Vec<AgyAccountSnapshot>> {
        self.ensure_default_agy_accounts()?;
        let mut stmt = self.conn.prepare(
            "SELECT id, label, is_active, payload_json, updated_at, bound_email, has_unrecorded_activity
             FROM agy_accounts
             ORDER BY sort_order ASC, id ASC",
        )?;
        let iter = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let label: String = r.get(1)?;
            let is_active: i64 = r.get(2)?;
            let payload_json: String = r.get(3)?;
            let updated_raw: Option<String> = r.get(4)?;
            let quotas: Vec<QuotaWindow> = serde_json::from_str(&payload_json).unwrap_or_default();
            let updated_at = updated_raw
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            Ok(AgyAccountSnapshot {
                id,
                label,
                is_active: is_active != 0,
                forecasts: crate::recovery::forecasts(&quotas),
                quotas,
                updated_at,
                bound_email: r.get(5)?,
                has_unrecorded_activity: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for item in iter {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn active_agy_account_id(&self) -> anyhow::Result<String> {
        self.ensure_default_agy_accounts()?;
        let active: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM agy_accounts WHERE is_active = 1 ORDER BY sort_order ASC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(active.unwrap_or_else(|| DEFAULT_PRIMARY_ACCOUNT_ID.to_string()))
    }

    pub fn save_active_agy_account_quotas(
        &self,
        windows: &[QuotaWindow],
        fetched_at: DateTime<Utc>,
    ) -> anyhow::Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        Self::ensure_default_agy_accounts_on(&tx)?;
        let active_id: String = tx.query_row(
            "SELECT id FROM agy_accounts WHERE is_active = 1 ORDER BY sort_order, id LIMIT 1",
            [],
            |r| r.get(0),
        )?;
        Self::write_agy_account_quotas(&tx, &active_id, windows, fetched_at)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn save_agy_quotas_if_current(
        &mut self,
        account_id: &str,
        identity: &AgyLocalIdentity,
        windows: &[QuotaWindow],
        started_at: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(slot) = AgyQuotaSlot::load(&tx, account_id)? else {
            return Ok(false);
        };
        // A manual network query has no independent desktop identity signal.
        if !slot.is_active || !identity.agrees_with(&slot.binding) || !slot.precedes(started_at) {
            return Ok(false);
        }
        Self::write_agy_account_quotas(&tx, account_id, windows, started_at)?;
        tx.commit()?;
        Ok(true)
    }

    pub(crate) fn save_pinland_quotas(
        &mut self,
        active_id: &str,
        identity: &AgyLocalIdentity,
        windows: &[QuotaWindow],
        scope: &str,
    ) -> anyhow::Result<crate::agy_passive::Import> {
        use crate::agy_passive::Import;
        use crate::recovery::pool_name;

        let Some(started_at) = windows.first().map(|w| w.fetched_at) else {
            return Ok(Import::Invalid);
        };
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(active) = AgyQuotaSlot::load(&tx, active_id)? else {
            return Ok(Import::IdentityPending);
        };
        if !active.is_active || !active.precedes(started_at) {
            return Ok(Import::IdentityPending);
        }

        // Select the paired slot under the same lock as the update. A report
        // may change the selection, never an existing account association.
        let owner = tx
            .query_row(
                "SELECT id FROM agy_accounts WHERE pinland_scope = ?1",
                [scope],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        let target_id = owner.as_deref().unwrap_or(active_id);
        let target = if target_id == active_id {
            active
        } else {
            let Some(slot) = AgyQuotaSlot::load(&tx, target_id)? else {
                return Ok(Import::IdentityPending);
            };
            slot
        };
        if owner.is_some() {
            // The onboarding email can lag a real switch, while the shared
            // credential file may follow Gemini instead of the desktop.
            if !(identity.matches_email(&target.binding) || identity.matches_scope(&target.binding))
                || !target.precedes(started_at)
            {
                return Ok(Import::IdentityPending);
            }
        } else {
            // A new pairing still requires both local identifiers to agree.
            if target.pinland_scope.is_some()
                || !identity.matches_email(&target.binding)
                || !identity.matches_scope(&target.binding)
            {
                return Ok(Import::IdentityPending);
            }
            tx.execute(
                "UPDATE agy_accounts SET pinland_scope = ?1 WHERE id = ?2",
                params![scope, active_id],
            )?;
        }

        // Validate against the report's own account, not the previous selection.
        if target.quotas.iter().any(|old| {
            !windows
                .iter()
                .any(|new| pool_name(&old.group) == pool_name(&new.group))
        }) {
            return Ok(Import::Invalid);
        }
        if target_id != active_id {
            // Correcting a stale selection is not evidence that the old
            // account was used. Transcript timestamps are shared by all logins.
            tx.execute("UPDATE agy_accounts SET is_active = (id = ?1)", [target_id])?;
        }
        Self::write_agy_account_quotas(&tx, target_id, windows, started_at)?;
        tx.commit()?;
        Ok(Import::Updated)
    }

    fn write_agy_account_quotas(
        conn: &Connection,
        account_id: &str,
        windows: &[QuotaWindow],
        fetched_at: DateTime<Utc>,
    ) -> anyhow::Result<()> {
        let json = serde_json::to_string(windows)?;
        let ts = fetched_at.to_rfc3339();
        conn.execute(
            "UPDATE agy_accounts SET payload_json = ?1, updated_at = ?2,
                has_unrecorded_activity = 0 WHERE id = ?3",
            params![json, ts, account_id],
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO quota_cache (tool, payload_json, fetched_at) VALUES (?1, ?2, ?3)",
            params![ToolKind::Antigravity.as_str(), json, ts],
        )?;
        Ok(())
    }

    pub fn reconcile_agy_identity(
        &mut self,
        identity: &AgyLocalIdentity,
        latest_local_log_at: Option<DateTime<Utc>>,
    ) -> anyhow::Result<IdentityReconcileResult> {
        let identity = identity.normalized();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::ensure_default_agy_accounts_on(&tx)?;
        let accounts = {
            let mut stmt = tx.prepare(
                "SELECT id, updated_at, bound_email, bound_scope, pinland_scope IS NOT NULL FROM agy_accounts
                 ORDER BY is_active DESC, sort_order, id",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    AgyLocalIdentity {
                        email: r.get(2)?,
                        user_scope: r.get(3)?,
                    }
                    .normalized(),
                    r.get::<_, bool>(4)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let Some((active_id, active_updated_at, active_binding, paired)) = accounts.first() else {
            bail!("未找到活跃的 Antigravity 账号档位");
        };
        if !identity.is_valid() {
            return Ok(IdentityReconcileResult {
                active_account_id: active_id.clone(),
                switched: false,
                can_fetch_quota: !active_binding.is_valid(),
            });
        }

        let email_match = accounts
            .iter()
            .find(|(_, _, bound, _)| identity.matches_email(bound));
        let scope_match = accounts
            .iter()
            .find(|(_, _, bound, _)| identity.matches_scope(bound));
        // Either local file can point at the other account. Keep the previous
        // desktop selection until a fresh, paired report resolves the conflict.
        // Re-reading the same files after a restart must not undo that choice.
        let crossed = email_match
            .zip(scope_match)
            .is_some_and(|(e, s)| e.0 != s.0);
        if *paired && (crossed || identity.email.is_none() || identity.user_scope.is_none()) {
            return Ok(IdentityReconcileResult {
                active_account_id: active_id.clone(),
                switched: false,
                can_fetch_quota: false,
            });
        }
        let target = email_match
            .or(scope_match)
            .or_else(|| accounts.iter().find(|(_, _, bound, _)| !bound.is_valid()));
        let (target_id, binding) = if let Some((id, _, bound, _)) = target {
            let binding = AgyLocalIdentity {
                email: bound
                    .email
                    .clone()
                    .or_else(|| identity.email.clone().filter(|_| email_match.is_none())),
                user_scope: bound.user_scope.clone().or_else(|| {
                    identity
                        .user_scope
                        .clone()
                        .filter(|_| scope_match.is_none())
                }),
            };
            if binding != *bound {
                tx.execute(
                    "UPDATE agy_accounts SET bound_email = ?1, bound_scope = ?2 WHERE id = ?3",
                    params![binding.email, binding.user_scope, id],
                )?;
            }
            (id.clone(), binding)
        } else {
            let (id, next_order): (String, i64) = tx.query_row(
                "SELECT 'acc-' || lower(hex(randomblob(16))), COALESCE(MAX(sort_order), -1) + 1 FROM agy_accounts",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let label = identity
                .email
                .as_deref()
                .and_then(|email| email.split('@').next())
                .filter(|prefix| !prefix.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("账号 {}", accounts.len() + 1));
            tx.execute(
                "INSERT INTO agy_accounts (id, label, sort_order, bound_email, bound_scope)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, label, next_order, identity.email, identity.user_scope],
            )?;
            (id, identity.clone())
        };

        let switched = target_id != *active_id;
        if switched {
            let updated_at = active_updated_at
                .as_deref()
                .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok());
            if latest_local_log_at
                .zip(updated_at)
                .is_some_and(|(log, updated)| log > updated.with_timezone(&Utc))
            {
                tx.execute(
                    "UPDATE agy_accounts SET has_unrecorded_activity = 1 WHERE id = ?1",
                    [active_id],
                )?;
            }
            Self::activate_agy_account(&tx, &target_id)?;
        }
        let can_fetch_quota = identity.agrees_with(&binding) && !crossed;
        tx.commit()?;
        Ok(IdentityReconcileResult {
            active_account_id: target_id,
            switched,
            can_fetch_quota,
        })
    }

    pub fn set_active_agy_account(
        &mut self,
        account_id: &str,
    ) -> anyhow::Result<Vec<AgyAccountSnapshot>> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::ensure_default_agy_accounts_on(&tx)?;
        Self::activate_agy_account(&tx, account_id)?;
        tx.commit()?;
        self.list_agy_accounts()
    }

    fn activate_agy_account(conn: &Connection, account_id: &str) -> anyhow::Result<()> {
        let target: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT payload_json, updated_at FROM agy_accounts WHERE id = ?1",
                [account_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((payload_json, updated_at)) = target else {
            bail!("未找到 Antigravity 账号档位: {account_id}");
        };

        conn.execute(
            "UPDATE agy_accounts SET is_active = (id = ?1)",
            [account_id],
        )?;
        let quotas: Vec<QuotaWindow> = serde_json::from_str(&payload_json).unwrap_or_default();
        if let Some(ts) = updated_at.filter(|_| !quotas.is_empty()) {
            conn.execute(
                "INSERT OR REPLACE INTO quota_cache (tool, payload_json, fetched_at)
                 VALUES (?1, ?2, ?3)",
                params![ToolKind::Antigravity.as_str(), payload_json, ts],
            )?;
        } else {
            conn.execute(
                "DELETE FROM quota_cache WHERE tool = ?1",
                [ToolKind::Antigravity.as_str()],
            )?;
        }
        Ok(())
    }

    pub fn upsert_agy_account(
        &self,
        id: Option<&str>,
        label: &str,
    ) -> anyhow::Result<Vec<AgyAccountSnapshot>> {
        self.ensure_default_agy_accounts()?;
        let trimmed = label.trim();
        if trimmed.is_empty() {
            bail!("账号名称不能为空");
        }
        if let Some(existing_id) = id {
            let changed = self.conn.execute(
                "UPDATE agy_accounts SET label = ?1 WHERE id = ?2",
                params![trimmed, existing_id],
            )?;
            if changed == 0 {
                bail!("未找到 Antigravity 账号档位: {existing_id}");
            }
        } else {
            let next_order: i64 = self.conn.query_row(
                "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM agy_accounts",
                [],
                |r| r.get(0),
            )?;
            let new_id = format!("acc-{}", Utc::now().timestamp_millis());
            self.conn.execute(
                "INSERT INTO agy_accounts (id, label, sort_order, is_active, payload_json, updated_at)
                 VALUES (?1, ?2, ?3, 0, '[]', NULL)",
                params![new_id, trimmed, next_order],
            )?;
        }
        self.list_agy_accounts()
    }

    pub fn delete_agy_account(
        &mut self,
        account_id: &str,
    ) -> anyhow::Result<Vec<AgyAccountSnapshot>> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::ensure_default_agy_accounts_on(&tx)?;
        let count: i64 = tx.query_row("SELECT COUNT(*) FROM agy_accounts", [], |r| r.get(0))?;
        if count <= 1 {
            bail!("至少需要保留一个 Antigravity 账号档位");
        }
        let was_active: Option<i64> = tx
            .query_row(
                "SELECT is_active FROM agy_accounts WHERE id = ?1",
                [account_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(was_active) = was_active else {
            bail!("未找到 Antigravity 账号档位: {account_id}");
        };

        tx.execute("DELETE FROM agy_accounts WHERE id = ?1", [account_id])?;

        if was_active != 0 {
            let first_id: String = tx.query_row(
                "SELECT id FROM agy_accounts ORDER BY sort_order ASC, id ASC LIMIT 1",
                [],
                |r| r.get(0),
            )?;
            Self::activate_agy_account(&tx, &first_id)?;
        }
        tx.commit()?;
        self.list_agy_accounts()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn sample_window(group: &str, remaining: f64, now: DateTime<Utc>) -> QuotaWindow {
        QuotaWindow {
            tool: ToolKind::Antigravity,
            group: group.to_string(),
            window: "5h".to_string(),
            remaining_percent: remaining,
            used_percent: 100.0 - remaining,
            resets_at: Some(now + Duration::hours(2)),
            source: "agy-cli".to_string(),
            fetched_at: now,
        }
    }

    #[test]
    fn upgrades_usage_cache_without_reusing_old_counts_or_touching_account_data() {
        let db = DuetDb {
            conn: Connection::open_in_memory().unwrap(),
        };
        db.conn.execute_batch("
            CREATE TABLE file_cursors (file_key TEXT PRIMARY KEY,mtime_ns INTEGER,file_size INTEGER);
            INSERT INTO file_cursors VALUES ('agy:x',1,2);
            CREATE TABLE agy_usage_daily (file_key TEXT,date TEXT,model TEXT,input INTEGER,
                cached_input INTEGER,output INTEGER,reasoning INTEGER,total INTEGER,
                PRIMARY KEY(file_key,date,model));
            INSERT INTO agy_usage_daily VALUES ('agy:x','2026-12-17','model',10,2,1,0,11);
            CREATE TABLE codex_archive_files (root TEXT,path TEXT,mtime_nanos INTEGER,size INTEGER,
                session_id TEXT,parent_id TEXT,signatures BLOB,fork_events_json TEXT,PRIMARY KEY(root,path));
            INSERT INTO codex_archive_files VALUES ('root','file',1,2,'x',NULL,X'99','[]');
            CREATE TABLE codex_archive_daily (root TEXT,path TEXT,date TEXT,model TEXT,input INTEGER,
                cached_input INTEGER,output INTEGER,reasoning INTEGER,total INTEGER,
                PRIMARY KEY(root,path,date,model));
            INSERT INTO codex_archive_daily VALUES ('root','file','2026-12-17','model',10,2,1,0,11);
        ").unwrap();
        db.init_schema().unwrap();
        let before = db.list_agy_accounts().unwrap();
        db.init_schema().unwrap();
        assert_eq!(db.list_agy_accounts().unwrap(), before);
        assert_eq!(db.get_cursor("agy:x").unwrap(), None);
        assert!(db.codex_archive_cursors("root").unwrap().is_empty());
        assert_eq!(db.load_all_agy_usage().unwrap()[0].total, 11);
        assert_eq!(db.codex_archive_daily("root").unwrap()["file"][0].total, 11);
        assert_eq!(
            db.codex_archive_daily("root").unwrap()["file"][0].pricing_tier,
            ""
        );
    }

    #[test]
    fn migrates_codex_archive_daily_v3_to_v4_preserving_rows() {
        let db = DuetDb {
            conn: Connection::open_in_memory().unwrap(),
        };
        db.conn.execute_batch("
            CREATE TABLE codex_archive_files (root TEXT,path TEXT,mtime_nanos INTEGER,size INTEGER,
                session_id TEXT,parent_id TEXT,signatures BLOB,fork_events_json TEXT,
                usage_version TEXT NOT NULL DEFAULT '3:+08:00',PRIMARY KEY(root,path));
            INSERT INTO codex_archive_files VALUES ('root','file',1,2,'x',NULL,X'99','[]','3:+08:00');
            CREATE TABLE codex_archive_daily (root TEXT,path TEXT,date TEXT,model TEXT,input INTEGER,
                cached_input INTEGER,output INTEGER,reasoning INTEGER,total INTEGER,
                utc_date TEXT NOT NULL DEFAULT '',
                PRIMARY KEY(root,path,date,model,utc_date));
            INSERT INTO codex_archive_daily VALUES ('root','file','2026-12-27','gpt-6.3-astra',100,80,20,5,120,'2026-12-26');
        ").unwrap();
        db.init_schema().unwrap();
        db.init_schema().unwrap();
        // v3 cursor invalidated by bump to v4 so files get re-parsed with pricing_tier
        assert!(db.codex_archive_cursors("root").unwrap().is_empty());
        let row = &db.codex_archive_daily("root").unwrap()["file"][0];
        assert_eq!(row.total, 120);
        assert_eq!(row.utc_date, "2026-12-26");
        assert_eq!(row.pricing_tier, "");
    }

    #[test]
    fn seeds_primary_and_secondary_and_migrates_existing_cache() {
        let conn = Connection::open_in_memory().unwrap();
        let db = DuetDb { conn };
        db.conn
            .execute_batch(
                "CREATE TABLE quota_cache (tool TEXT PRIMARY KEY, payload_json TEXT NOT NULL, fetched_at TEXT NOT NULL);",
            )
            .unwrap();
        let now = Utc::now();
        let win = vec![sample_window("Gemini Models", 72.0, now)];
        db.save_quota_cache(ToolKind::Antigravity, &win, now).unwrap();

        db.init_schema().unwrap();
        let accounts = db.list_agy_accounts().unwrap();
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].id, DEFAULT_PRIMARY_ACCOUNT_ID);
        assert_eq!(accounts[0].label, "主账号");
        assert!(accounts[0].is_active);
        assert_eq!(accounts[0].quotas.len(), 1);
        assert_eq!(accounts[0].quotas[0].remaining_percent, 72.0);
        assert_eq!(accounts[1].id, DEFAULT_SECONDARY_ACCOUNT_ID);
        assert_eq!(accounts[1].label, "备用账号");
        assert!(!accounts[1].is_active);
        assert!(accounts[1].quotas.is_empty());
    }

    #[test]
    fn switching_active_account_freezes_previous_snapshot() {
        let mut db = DuetDb::open_in_memory().unwrap();
        let now = Utc::now();
        let primary_win = vec![sample_window("Gemini Models", 40.0, now)];
        db.save_active_agy_account_quotas(&primary_win, now).unwrap();

        let accounts = db.set_active_agy_account(DEFAULT_SECONDARY_ACCOUNT_ID).unwrap();
        assert!(!accounts[0].is_active);
        assert_eq!(accounts[0].quotas[0].remaining_percent, 40.0);
        assert!(accounts[1].is_active);
        assert!(accounts[1].quotas.is_empty());
        // quota_cache should be cleared for empty secondary account
        assert!(db.load_quota_cache(ToolKind::Antigravity).unwrap().is_empty());

        let secondary_win = vec![sample_window("Gemini Models", 95.0, now)];
        db.save_active_agy_account_quotas(&secondary_win, now).unwrap();

        let accounts = db.list_agy_accounts().unwrap();
        assert_eq!(accounts[0].quotas[0].remaining_percent, 40.0);
        assert_eq!(accounts[1].quotas[0].remaining_percent, 95.0);

        // Switching back to primary restores primary's quota_cache
        db.set_active_agy_account(DEFAULT_PRIMARY_ACCOUNT_ID).unwrap();
        let cached = db.load_quota_cache(ToolKind::Antigravity).unwrap();
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].remaining_percent, 40.0);
    }

    fn identity(email: Option<&str>, scope: Option<&str>) -> AgyLocalIdentity {
        AgyLocalIdentity {
            email: email.map(str::to_owned),
            user_scope: scope.map(str::to_owned),
        }
    }

    #[test]
    fn migrates_an_existing_account_table_idempotently() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("duet.db");
        let legacy = Connection::open(&path).unwrap();
        legacy
            .execute_batch(
                "CREATE TABLE agy_accounts (
                id TEXT PRIMARY KEY, label TEXT NOT NULL, sort_order INTEGER NOT NULL DEFAULT 0,
                is_active INTEGER NOT NULL DEFAULT 0, payload_json TEXT NOT NULL DEFAULT '[]',
                updated_at TEXT
            );",
            )
            .unwrap();
        let now = Utc::now();
        let quotas = vec![sample_window("Gemini Models", 66.0, now)];
        legacy
            .execute(
                "INSERT INTO agy_accounts (id, label, is_active, payload_json, updated_at)
             VALUES ('primary', '我的主账号', 1, ?1, ?2)",
                params![serde_json::to_string(&quotas).unwrap(), now.to_rfc3339()],
            )
            .unwrap();
        drop(legacy);

        for _ in 0..2 {
            let db = DuetDb::open(&path).unwrap();
            let accounts = db.list_agy_accounts().unwrap();
            assert_eq!(accounts.len(), 1);
            assert_eq!(accounts[0].label, "我的主账号");
            assert!(accounts[0].is_active);
            assert_eq!(accounts[0].quotas, quotas);
            assert_eq!(accounts[0].updated_at, Some(now));
            assert_eq!(accounts[0].bound_email, None);
            assert!(!accounts[0].has_unrecorded_activity);
            let scope: Option<String> = db
                .conn
                .query_row(
                    "SELECT bound_scope FROM agy_accounts WHERE id = 'primary'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(scope, None);
        }
    }

    #[test]
    fn reconciles_first_second_and_third_accounts_and_restores_frozen_quota() {
        let mut db = DuetDb::open_in_memory().unwrap();
        let now = Utc::now();
        let primary_quotas = vec![sample_window("Gemini Models", 42.0, now)];
        db.save_active_agy_account_quotas(&primary_quotas, now)
            .unwrap();

        let first = identity(Some("FIRST@example.com"), None);
        let second = identity(Some("second@example.com"), Some("scope-2"));
        let third = identity(Some("third@example.com"), Some("scope-3"));
        let result = db.reconcile_agy_identity(&first, None).unwrap();
        assert_eq!(result.active_account_id, DEFAULT_PRIMARY_ACCOUNT_ID);
        assert!(!result.switched);
        assert!(result.can_fetch_quota);
        let accounts = db.list_agy_accounts().unwrap();
        assert_eq!(accounts[0].label, "主账号");
        assert_eq!(
            accounts[0].bound_email.as_deref(),
            Some("first@example.com")
        );
        assert_eq!(accounts[0].quotas, primary_quotas);
        assert_eq!(accounts[0].updated_at, Some(now));

        let first_full = identity(Some("first@EXAMPLE.COM"), Some("scope-1"));
        let completed = db.reconcile_agy_identity(&first_full, None).unwrap();
        assert!(!completed.switched);

        let log_at = now + Duration::minutes(1);
        let result = db.reconcile_agy_identity(&second, Some(log_at)).unwrap();
        assert!(result.switched);
        assert_eq!(result.active_account_id, DEFAULT_SECONDARY_ACCOUNT_ID);
        let accounts = db.list_agy_accounts().unwrap();
        assert_eq!(accounts.len(), 2);
        assert!(!accounts[0].is_active);
        assert_eq!(accounts[0].quotas, primary_quotas);
        assert_eq!(accounts[0].updated_at, Some(now));
        assert!(accounts[0].has_unrecorded_activity);
        assert_eq!(accounts[1].label, "备用账号");
        assert_eq!(
            accounts[1].bound_email.as_deref(),
            Some("second@example.com")
        );
        assert!(accounts[1].is_active);
        assert!(db
            .load_quota_cache(ToolKind::Antigravity)
            .unwrap()
            .is_empty());

        let secondary_quotas = vec![sample_window("Gemini Models", 93.0, log_at)];
        db.save_active_agy_account_quotas(&secondary_quotas, log_at)
            .unwrap();
        let result = db
            .reconcile_agy_identity(&identity(None, Some("scope-1")), Some(log_at))
            .unwrap();
        assert!(result.switched);
        assert_eq!(result.active_account_id, DEFAULT_PRIMARY_ACCOUNT_ID);
        let accounts = db.list_agy_accounts().unwrap();
        assert_eq!(accounts.len(), 2);
        assert!(accounts[0].has_unrecorded_activity);
        assert!(!accounts[1].has_unrecorded_activity);
        assert_eq!(accounts[1].quotas, secondary_quotas);
        assert_eq!(
            db.load_quota_cache(ToolKind::Antigravity).unwrap(),
            primary_quotas
        );

        let fetched_at = log_at + Duration::seconds(5);
        let refreshed = vec![sample_window("Gemini Models", 35.0, fetched_at)];
        db.save_active_agy_account_quotas(&refreshed, fetched_at)
            .unwrap();
        let result = db.reconcile_agy_identity(&third, Some(log_at)).unwrap();
        assert!(result.switched);
        let accounts = db.list_agy_accounts().unwrap();
        assert_eq!(accounts.len(), 3);
        assert_eq!(accounts[0].quotas, refreshed);
        assert!(!accounts[0].has_unrecorded_activity);
        assert_eq!(accounts[2].id, result.active_account_id);
        assert_eq!(accounts[2].label, "third");
        assert!(accounts[2].is_active);
        assert!(accounts[2].quotas.is_empty());

        db.reconcile_agy_identity(&identity(None, Some("scope-4")), None)
            .unwrap();
        assert_eq!(db.list_agy_accounts().unwrap()[3].label, "账号 4");
    }

    #[test]
    fn keeps_quotas_safe_when_identity_changes_during_a_probe() {
        let mut db = DuetDb::open_in_memory().unwrap();
        let now = Utc::now();
        let first = identity(Some("first@example.com"), Some("scope-1"));
        let second = identity(Some("second@example.com"), Some("scope-2"));
        let mixed = identity(Some("second@example.com"), Some("scope-1"));
        let primary_quotas = vec![sample_window("Gemini Models", 43.0, now)];
        let unknown_quotas = vec![sample_window("Gemini Models", 99.0, now)];
        db.reconcile_agy_identity(&first, None).unwrap();
        db.save_active_agy_account_quotas(&primary_quotas, now)
            .unwrap();
        assert!(
            !db.reconcile_agy_identity(&mixed, None)
                .unwrap()
                .can_fetch_quota
        );
        assert!(
            !db.reconcile_agy_identity(&AgyLocalIdentity::default(), None)
                .unwrap()
                .can_fetch_quota
        );

        db.reconcile_agy_identity(&second, None).unwrap();
        assert!(!db
            .save_agy_quotas_if_current(DEFAULT_PRIMARY_ACCOUNT_ID, &first, &unknown_quotas, now)
            .unwrap());
        let result = db.reconcile_agy_identity(&mixed, None).unwrap();
        assert_eq!(result.active_account_id, DEFAULT_SECONDARY_ACCOUNT_ID);
        assert!(!result.can_fetch_quota);
        assert!(!db
            .save_agy_quotas_if_current(DEFAULT_SECONDARY_ACCOUNT_ID, &mixed, &unknown_quotas, now)
            .unwrap());
        let accounts = db.list_agy_accounts().unwrap();
        assert_eq!(accounts[0].quotas, primary_quotas);
        assert!(accounts[1].quotas.is_empty());

        let newer = now + Duration::seconds(10);
        let secondary_quotas = vec![sample_window("Gemini Models", 55.0, newer)];
        assert!(db
            .save_agy_quotas_if_current(
                DEFAULT_SECONDARY_ACCOUNT_ID,
                &second,
                &secondary_quotas,
                newer
            )
            .unwrap());
        assert!(!db
            .save_agy_quotas_if_current(DEFAULT_SECONDARY_ACCOUNT_ID, &second, &unknown_quotas, now)
            .unwrap());
        assert_eq!(
            db.load_quota_cache(ToolKind::Antigravity).unwrap(),
            secondary_quotas
        );
    }

    #[test]
    fn mark_alert_if_new_dedups_jittering_reset_timestamps_and_anchors_cycle() {
        let dir = tempfile::tempdir().unwrap();
        let db = DuetDb::open(&dir.path().join("duet.db")).unwrap();

        let anchor = "2026-12-19T21:55:35+00:00";
        assert!(db.mark_alert_if_new("codex:Codex:weekly", anchor, "20").unwrap());
        // +1s, +66s, and +13m jitter within the same reset cycle must not re-fire.
        assert!(!db
            .mark_alert_if_new("codex:Codex:weekly", "2026-12-19T21:55:36+00:00", "20")
            .unwrap());
        assert!(!db
            .mark_alert_if_new("codex:Codex:weekly", "2026-12-19T21:56:41+00:00", "20")
            .unwrap());
        assert!(!db
            .mark_alert_if_new("codex:Codex:weekly", "2026-12-19T22:08:35+00:00", "20")
            .unwrap());
        // Next week's reset cycle fires once again.
        assert!(db
            .mark_alert_if_new("codex:Codex:weekly", "2026-12-26T21:55:35+00:00", "20")
            .unwrap());
        assert!(!db
            .mark_alert_if_new("codex:Codex:weekly", "2026-12-26T21:55:42+00:00", "20")
            .unwrap());
    }

    #[test]
    fn mark_alert_if_new_allows_stricter_level_in_same_jittered_cycle() {
        let dir = tempfile::tempdir().unwrap();
        let db = DuetDb::open(&dir.path().join("duet.db")).unwrap();

        assert!(db
            .mark_alert_if_new("codex:Codex:weekly", "2026-12-19T21:55:35+00:00", "20")
            .unwrap());
        assert!(db
            .mark_alert_if_new("codex:Codex:weekly", "2026-12-19T21:55:38+00:00", "5")
            .unwrap());
        // Neither level repeats despite further jitter; stored anchor remains the original timestamp.
        assert!(!db
            .mark_alert_if_new("codex:Codex:weekly", "2026-12-19T21:55:40+00:00", "20")
            .unwrap());
        assert!(!db
            .mark_alert_if_new("codex:Codex:weekly", "2026-12-19T21:55:40+00:00", "5")
            .unwrap());
    }
}
