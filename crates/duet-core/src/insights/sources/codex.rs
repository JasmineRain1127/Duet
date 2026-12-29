use super::{read_only, Projects};
use crate::insights::{Role, Scan, ToolCounts};
use crate::ToolKind::Codex;
use chrono::{DateTime, Days, Local, Utc};
use rusqlite::Connection;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
};

pub(super) fn file_id(path: &Path) -> &str {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let stem = name.trim_end_matches(".zst").trim_end_matches(".jsonl");
    stem.get(stem.len().saturating_sub(36)..).unwrap_or(stem)
}

fn reader(path: &Path) -> io::Result<Box<dyn BufRead>> {
    let f = File::open(path)?;
    if path.extension().is_some_and(|x| x == "zst") {
        Ok(Box::new(BufReader::new(zstd::Decoder::new(f)?)))
    } else {
        Ok(Box::new(BufReader::new(f)))
    }
}

fn meta(path: &Path) -> Option<Value> {
    let mut line = Vec::new();
    let mut reader = reader(path).ok()?;
    for _ in 0..4 {
        line.clear();
        if reader.read_until(b'\n', &mut line).ok()? == 0 {
            break;
        }
        let Ok(mut v) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if v["type"] == "session_meta" {
            return Some(v["payload"].take());
        }
    }
    None
}

fn role(kind: &str, source: &str) -> Role {
    match kind {
        "guardian_review" => Role::Review,
        "subagent" => Role::Child,
        _ if source.contains("guardian") => Role::Review,
        _ if source.contains("subagent") => Role::Child,
        "user" | "chatgpt_handoff" | "voice_chat" | "realtime_voice" => Role::Main,
        "" if matches!(source, "vscode" | "exec" | "cli" | "app_server") => Role::Main,
        _ => Role::Unknown,
    }
}

pub(super) fn sessions(
    scan: &mut Scan,
    db: Option<&Connection>,
    files: &[PathBuf],
    projects: &Projects,
) -> HashMap<String, String> {
    let mut ids = HashMap::new();
    if let Some(db) = db {
        let sql = "SELECT id, coalesce(thread_source,''), coalesce(source,''),
                          cwd, project_id, rollout_path FROM threads";
        let fallback = "SELECT id, '', source, cwd, NULL, rollout_path FROM threads";
        if let Ok(mut stmt) = db.prepare(sql).or_else(|_| db.prepare(fallback)) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            }) {
                for (id, kind, source, cwd, project, rollout) in rows.flatten() {
                    let session = scan.session(Codex, &id);
                    session.role = role(&kind, &source);
                    session.project = projects.resolve(Path::new(&cwd), project.as_deref());
                    if let Some(path) = rollout.filter(|p| !p.is_empty()) {
                        ids.insert(file_id(Path::new(&path)).to_owned(), id.clone());
                    }
                    ids.insert(id.clone(), id);
                }
            }
        }
        if let Ok(mut stmt) = db.prepare("SELECT child_thread_id FROM thread_spawn_edges") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for child in rows.flatten() {
                    let s = scan.session(Codex, &child);
                    if s.role != Role::Review {
                        s.role = Role::Child;
                    }
                }
            }
        }
    }
    if ids.is_empty() && !files.is_empty() {
        scan.warn("Codex 线程索引缺失，部分项目和会话层级可能未识别。");
    }
    for file in files {
        let fid = file_id(file);
        if ids.contains_key(fid) {
            continue;
        }
        // A paginated file can have its own UUID but belong to the same logical thread.
        // A normal fork can contain its parent's metadata, so don't use that as an alias.
        let Some(m) = meta(file) else { continue };
        let id = if m["history_mode"] == "paginated" {
            m["id"].as_str().unwrap_or(fid)
        } else {
            fid
        };
        if !ids.contains_key(id) {
            let s = scan.session(Codex, id);
            if s.role == Role::Unknown {
                s.role = role(
                    m["thread_source"].as_str().unwrap_or_default(),
                    m["source"].as_str().unwrap_or(&m["source"].to_string()),
                );
            }
            if let Some(cwd) = m["cwd"].as_str() {
                s.project = projects.resolve(Path::new(cwd), None);
            }
        }
        ids.insert(fid.to_string(), id.to_string());
    }
    ids
}

fn user_text(item: &Value) -> String {
    item["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["type"] == "text")
        .filter_map(|x| x["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn tool(counts: &mut ToolCounts, ty: &str, failed: bool) {
    match ty {
        "commandexecution" => counts.commands += 1,
        "imageview" => counts.images += 1,
        "filechange" => counts.edits += 1,
        "mcptoolcall" => {
            counts.mcp += 1;
            counts.mcp_failed += u32::from(failed);
        }
        "websearch" => counts.web += 1,
        "collabagenttoolcall" => counts.collaboration += 1,
        "imagegeneration" => counts.generation += 1,
        "dynamictoolcall" => counts.other += 1,
        _ => {}
    }
}

#[derive(Default)]
struct Items {
    covered: HashSet<String>,
    seen: HashSet<(String, String)>,
}

impl Items {
    fn accept(&mut self, scan: &mut Scan, id: &str, key: &str, kind: &str) -> Option<String> {
        let role = scan.session(Codex, id).role;
        if role == Role::Review {
            return None;
        }
        let ty = kind.to_ascii_lowercase();
        if (ty == "usermessage" && role == Role::Child)
            || (scan.cloud.is_some() && ty != "usermessage")
        {
            return None;
        }
        if !key.is_empty() && !self.seen.insert((ty.clone(), key.to_owned())) {
            return None;
        }
        Some(ty)
    }

    fn history(
        &mut self,
        scan: &mut Scan,
        root: &Path,
        ids: &HashMap<String, String>,
    ) -> rusqlite::Result<()> {
        let db = read_only(&root.join("thread_history_1.sqlite"))?;
        let words = scan.cloud.is_some();
        let mut sources = db.prepare("SELECT DISTINCT thread_id FROM thread_items")?;
        let covered = sources
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<HashSet<_>>>()?;
        let mut q = db.prepare(if words {
            "SELECT thread_id,item_id,item_type,created_at_ms,item_json FROM thread_items WHERE item_type='userMessage'"
        } else {
            "SELECT thread_id,item_id,item_type,created_at_ms,
             CASE WHEN item_type='mcpToolCall' AND json_valid(item_json) THEN json_extract(item_json,'$.status') END
             FROM thread_items WHERE created_at_ms>=?1 AND item_type IN ('userMessage','commandExecution',
             'imageView','fileChange','mcpToolCall','webSearch','collabAgentToolCall','imageGeneration','dynamicToolCall')"
        })?;
        let min = (scan.today - Days::new(31))
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let mut rows = if words { q.query([])? } else { q.query([min])? };
        while let Some(r) = rows.next()? {
            let raw = r.get_ref(0)?.as_str()?;
            let id = ids.get(raw).map(String::as_str).unwrap_or(raw);
            let Some(when) = DateTime::from_timestamp_millis(r.get(3)?) else {
                continue;
            };
            let Some(ty) = self.accept(scan, id, r.get_ref(1)?.as_str()?, r.get_ref(2)?.as_str()?)
            else {
                continue;
            };
            if ty == "usermessage" {
                scan.message(Codex, id, when, || {
                    r.get_ref(4)
                        .ok()
                        .and_then(|j| j.as_str().ok())
                        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                        .map(|v| user_text(&v))
                        .unwrap_or_default()
                });
            } else {
                let failed = r.get_ref(4)?.as_str().is_ok_and(|s| s == "failed");
                scan.daily(Codex, id, when.with_timezone(&Local).date_naive(), |a| {
                    tool(&mut a.tools, &ty, failed)
                });
            }
        }
        self.covered = covered;
        Ok(())
    }

    fn rollout(&mut self, scan: &mut Scan, path: &Path, id: &str) -> io::Result<()> {
        let mut f = reader(path)?;
        let mut buf = Vec::new();
        while {
            buf.clear();
            f.read_until(b'\n', &mut buf)? != 0
        } {
            if memchr::memmem::find(&buf[..buf.len().min(200)], b"item_completed").is_none() {
                continue;
            }
            let Ok(row) = serde_json::from_slice::<Value>(&buf) else {
                continue;
            };
            let p = &row["payload"];
            if row["type"] != "event_msg" || p["type"] != "item_completed" {
                continue;
            }
            let item = &p["item"];
            let Some(when) = p["started_at_ms"]
                .as_i64()
                .and_then(DateTime::from_timestamp_millis)
                .or_else(|| row["timestamp"].as_str()?.parse::<DateTime<Utc>>().ok())
            else {
                continue;
            };
            let Some(ty) = self.accept(
                scan,
                id,
                item["id"].as_str().unwrap_or_default(),
                item["type"].as_str().unwrap_or_default(),
            ) else {
                continue;
            };
            if ty == "usermessage" {
                scan.message(Codex, id, when, || user_text(item));
            } else {
                let failed = item["status"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("failed"));
                scan.daily(Codex, id, when.with_timezone(&Local).date_naive(), |a| {
                    tool(&mut a.tools, &ty, failed)
                });
            }
        }
        Ok(())
    }
}

pub(super) fn activity(
    scan: &mut Scan,
    root: &Path,
    files: &[PathBuf],
    ids: &HashMap<String, String>,
) {
    let mut items = Items::default();
    if items.history(scan, root, ids).is_err() {
        scan.warn("Codex 活动索引不可用，已改读本地会话记录。");
    }
    let plain: HashSet<_> = files
        .iter()
        .filter(|p| p.extension().is_some_and(|s| s == "jsonl"))
        .map(|p| file_id(p))
        .collect();
    for path in files {
        let fid = file_id(path);
        let id = ids.get(fid).map(String::as_str).unwrap_or(fid);
        if items.covered.contains(fid)
            || items.covered.contains(id)
            || (plain.contains(fid) && path.extension().is_some_and(|s| s == "zst"))
        {
            continue;
        }
        let r = scan.session(Codex, id).role;
        if r == Role::Review || (r == Role::Child && scan.cloud.is_some()) {
            continue;
        }
        if scan.cloud.is_none()
            && path
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| DateTime::<Local>::from(t).date_naive() < scan.today - Days::new(30))
        {
            continue;
        }
        if items.rollout(scan, path, id).is_err() {
            scan.warn("部分 Codex 历史记录无法读取。");
        }
    }
}
