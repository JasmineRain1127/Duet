use super::{read_only, unique_project, Projects};
use crate::insights::{Role, Scan, ToolCounts};
use crate::{agy_usage::parse_timestamp, ToolKind::Antigravity};
use chrono::{DateTime, Days, Local};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs::File,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
};
use url::Url;

#[derive(Default)]
struct Summary {
    parents: BTreeSet<String>,
    roots: BTreeSet<PathBuf>,
}

pub(super) fn sessions(scan: &mut Scan, brains: &[PathBuf], projects: &Projects) {
    let mut summaries = HashMap::<String, Summary>::new();
    for brain in brains {
        let Some(parent) = brain.parent() else {
            continue;
        };
        let path = parent.join("conversation_summaries.db");
        if !path.is_file() {
            continue;
        }
        let mut read = || -> rusqlite::Result<()> {
            let db = read_only(&path)?;
            let mut stmt = db.prepare(
                "SELECT conversation_id, workspace_uris, parent_conversation_id
                 FROM conversation_summaries",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let s = summaries.entry(row.get(0)?).or_default();
                if let Some(id) = row.get::<_, Option<String>>(2)?.filter(|p| !p.is_empty()) {
                    s.parents.insert(id);
                }
                let json: Option<String> = row.get(1)?;
                for uri in serde_json::from_str::<Vec<String>>(json.as_deref().unwrap_or("[]"))
                    .unwrap_or_default()
                {
                    if let Some(path) = Url::parse(&uri)
                        .ok()
                        .filter(|u| u.scheme() == "file")
                        .and_then(|u| u.to_file_path().ok())
                    {
                        s.roots.insert(path);
                    }
                }
            }
            Ok(())
        };
        if read().is_err() {
            scan.warn("部分 Antigravity 工作区和子任务信息不可用。");
        }
    }
    for (id, entry) in &summaries {
        let session = scan.session(Antigravity, id);
        session.role = if entry.parents.is_empty() {
            Role::Main
        } else {
            Role::Child
        };
        let mut seen = HashSet::new();
        let mut cur = entry;
        while cur.roots.is_empty() && cur.parents.len() == 1 {
            let parent = cur.parents.first().unwrap();
            if !seen.insert(parent) {
                break;
            }
            let Some(next) = summaries.get(parent) else {
                break;
            };
            cur = next;
        }
        session.project = unique_project(
            cur.roots
                .iter()
                .map(|p| projects.resolve(p, None))
                .collect(),
        );
    }
}

fn tools(row: &Value) -> ToolCounts {
    let mut c = ToolCounts::default();
    for call in row["tool_calls"].as_array().into_iter().flatten() {
        match call["name"].as_str().unwrap_or_default() {
            "run_command" => c.commands += 1,
            "view_image" => c.images += 1,
            "read_file" | "view_file" | "list_dir" | "grep_search" => c.reads += 1,
            "write_file" | "edit_file" => c.edits += 1,
            "search_web" | "webview_browser" => c.web += 1,
            "invoke_subagent" | "manage_subagents" | "send_message" => c.collaboration += 1,
            "generate_image" => c.generation += 1,
            "call_mcp_tool" => {
                c.mcp += 1;
                c.mcp_named += 1;
            }
            n if n.starts_with("mcp_") => c.mcp += 1,
            _ => c.other += 1,
        }
    }
    c
}

fn transcript(scan: &mut Scan, id: &str, path: &Path) -> io::Result<()> {
    let words = scan.cloud.is_some();
    let mut messages = HashSet::new();
    let mut actions = HashMap::new();
    let mut reader = BufReader::new(File::open(path)?);
    let mut line = Vec::new();
    while {
        line.clear();
        reader.read_until(b'\n', &mut line)? != 0
    } {
        if memchr::memmem::find(&line, b"USER_INPUT").is_none()
            && (words || memchr::memmem::find(&line, b"tool_calls").is_none())
        {
            continue;
        }
        let Ok(row) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let (Some(step), Some(when)) = (
            row["step_index"].as_u64(),
            parse_timestamp(&row["created_at"]),
        ) else {
            continue;
        };
        let key = (step, when);
        match row["type"].as_str() {
            Some("USER_INPUT") if row["source"] == "USER_EXPLICIT" => {
                let Some((_, request)) = row["content"]
                    .as_str()
                    .and_then(|s| s.split_once("<USER_REQUEST>"))
                else {
                    continue;
                };
                if messages.insert(key) {
                    scan.message(Antigravity, id, when, || {
                        request
                            .split_once("</USER_REQUEST>")
                            .map(|(s, _)| s.to_owned())
                            .unwrap_or_default()
                    });
                }
            }
            Some("PLANNER_RESPONSE") if !words => {
                actions.insert(key, tools(&row));
            }
            _ => {}
        }
    }
    // Retries at a different time can reuse an index.
    for ((_, time), counts) in actions {
        scan.daily(
            Antigravity,
            id,
            time.with_timezone(&Local).date_naive(),
            |a| a.tools.merge(&counts),
        );
    }
    Ok(())
}

pub(super) fn activity(scan: &mut Scan, files: &[(String, PathBuf)]) {
    let cutoff = scan.today - Days::new(30);
    for (id, path) in files {
        if path.extension().is_some_and(|e| e == "db") {
            scan.warn("部分 Antigravity 会话仅有用量，缺少消息和工具记录。");
            continue;
        }
        if scan.cloud.is_some() && scan.session(Antigravity, id).role == Role::Child {
            continue;
        }
        if scan.cloud.is_none()
            && path
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| DateTime::<Local>::from(t).date_naive() < cutoff)
        {
            continue;
        }
        if transcript(scan, id, path).is_err() {
            scan.warn("部分 Antigravity 消息记录无法读取。");
        }
    }
}
