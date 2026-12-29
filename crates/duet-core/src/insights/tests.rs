use super::*;
use crate::{
    db::DuetDb,
    ToolKind::{Antigravity, Codex},
};
use chrono::{Days, TimeZone};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn paths(dir: &Path) -> Sources {
    Sources {
        codex: dir.join("codex"),
        brains: vec![dir.join("agy/brain")],
        cache: dir.join("duet.db"),
        home: dir.into(),
    }
}

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2025, 6, 18).unwrap()
}

fn noon(ago: u64) -> DateTime<Utc> {
    Local
        .from_local_datetime(&(day() - Days::new(ago)).and_hms_opt(12, 0, 0).unwrap())
        .single()
        .unwrap()
        .to_utc()
}

#[test]
fn counts_complete_local_days_and_distinct_sessions() {
    let mut scan = Scan::new(day(), false);
    scan.session(Codex, "main").role = Role::Main;
    scan.session(Codex, "child").role = Role::Child;
    scan.session(Codex, "review").role = Role::Review;
    scan.session(Codex, "old").project = Project {
        key: "old".into(),
        label: "Inactive".into(),
    };
    scan.message(Codex, "old", noon(31), String::new);
    for age in [0, 1, 1, 7, 8, 30, 31] {
        for id in ["main", "child", "review", "unclassified"] {
            scan.message(Codex, id, noon(age), || {
                panic!("activity scan should not extract text")
            });
            scan.daily(Codex, id, day() - Days::new(age), |a| a.tokens += 1);
        }
    }
    let report = scan.finish();
    assert_eq!(report.through, day() - Days::new(1));
    assert_eq!((report.week.len(), report.month.len()), (1, 1));
    for (row, n, days) in [(&report.week[0], 3, 2), (&report.month[0], 5, 4)] {
        let a = &row.codex;
        assert_eq!((a.main_sessions, a.unknown_sessions), (1, 1));
        assert_eq!(a.active_dates.len(), days);
        assert_eq!(a.hours[12], 2 * n);
        assert_eq!((a.tokens, a.child_tokens), (2 * n as u64, n as u64));
    }
}

#[test]
fn no_sources_creates_neither_settings_nor_a_cache() {
    let dir = tempfile::tempdir().unwrap();
    let mut scan = Scan::new(day(), false);
    scan.read(&paths(dir.path()));
    let report = scan.finish();
    assert!(report.month.is_empty() && !report.warnings.is_empty());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn indexed_activity_joins_both_clients_and_preserves_retries() {
    let dir = tempfile::tempdir().unwrap();
    let roots = paths(dir.path());
    fs::create_dir_all(&roots.codex).unwrap();
    let state = Connection::open(roots.codex.join("state_5.sqlite")).unwrap();
    state.execute_batch("
        CREATE TABLE projects(id TEXT, name TEXT);
        CREATE TABLE project_roots(project_id TEXT, path TEXT);
        INSERT INTO projects VALUES('proj','Kit');
        INSERT INTO project_roots VALUES('proj','/work/Kit A'),('proj','/work/other');
        CREATE TABLE threads(id TEXT, thread_source TEXT, source TEXT, cwd TEXT, project_id TEXT, rollout_path TEXT);
        INSERT INTO threads VALUES ('owner','user','vscode','/work/other/lib',NULL,NULL),
            ('worker','user','vscode','/work/other','proj',NULL),
            ('review','guardian_review','vscode','/work/other',NULL,NULL);
        CREATE TABLE thread_spawn_edges(child_thread_id TEXT);
        INSERT INTO thread_spawn_edges VALUES('worker');").unwrap();
    let history = Connection::open(roots.codex.join("thread_history_1.sqlite")).unwrap();
    history.execute_batch("CREATE TABLE thread_items(thread_id TEXT, item_id TEXT, item_type TEXT, created_at_ms INTEGER, item_json TEXT);").unwrap();
    for (id, key, kind) in [
        ("review", "r", "userMessage"),
        ("worker", "c", "userMessage"),
        ("owner", "a", "userMessage"),
        ("owner", "a", "userMessage"),
        ("owner", "m", "mcpToolCall"),
        ("worker", "w", "commandExecution"),
        ("owner", "reply", "agentMessage"),
    ] {
        let item = json!({"status":"failed","content":[{"type":"text","text":"private-sentinel"}]});
        history
            .execute(
                "INSERT INTO thread_items VALUES (?1,?2,?3,?4,?5)",
                rusqlite::params![id, key, kind, noon(1).timestamp_millis(), item.to_string()],
            )
            .unwrap();
    }
    let brain = &roots.brains[0];
    fs::create_dir_all(brain).unwrap();
    let db = Connection::open(brain.parent().unwrap().join("conversation_summaries.db")).unwrap();
    db.execute_batch(r#"
        CREATE TABLE conversation_summaries(conversation_id TEXT, workspace_uris TEXT, parent_conversation_id TEXT);
        INSERT INTO conversation_summaries VALUES('one','["file:///work/Kit%20A"]',NULL),('two','[]','one');"#).unwrap();
    let t = noon(1);
    let msg = json!({"step_index":0,"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":t,"content":"<USER_REQUEST>private-sentinel</USER_REQUEST>"});
    let step = |time: DateTime<Utc>, tool: &str| json!({"step_index":1,"created_at":time,"type":"PLANNER_RESPONSE","status":"DONE","input_tokens":20,"output_tokens":10,"tool_calls":[{"name":tool}]});
    let first = step(t, "call_mcp_tool");
    for (id, entries) in [
        (
            "one",
            vec![
                msg.clone(),
                msg.clone(),
                json!({"step_index":2,"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":t,"content":"Model Selection"}),
                first.clone(),
                first.clone(),
                step(t + chrono::Duration::seconds(1), "mcp_example"),
            ],
        ),
        ("two", vec![msg, step(t, "run_command")]),
    ] {
        let p = brain.join(id).join(".system_generated/logs");
        fs::create_dir_all(&p).unwrap();
        fs::write(
            p.join("transcript_full.jsonl"),
            entries
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
    }
    let mut index = DuetDb::open(&roots.cache).unwrap();
    agy_usage::load_agy_usage_from_roots(&mut index, &roots.brains, noon(0)).unwrap();
    let mut scan = Scan::new(day(), false);
    scan.read(&roots);
    let report = scan.finish();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(report.week.len(), 1);
    let p = &report.week[0];
    assert_eq!(p.name, "Kit");
    let (c, a) = (&p.codex, &p.antigravity);
    assert_eq!(
        (c.hours[12], a.hours[12], c.main_sessions, a.main_sessions),
        (1, 1, 1, 1)
    );
    assert_eq!(
        (c.tools.mcp, c.tools.mcp_failed, c.child_tools.commands),
        (1, 1, 1)
    );
    assert_eq!(
        (a.tools.mcp, a.tools.mcp_named, a.child_tools.commands),
        (2, 1, 1)
    );
    assert_eq!((a.tokens, a.child_tokens), (60, 30));
    let body = serde_json::to_string(&report).unwrap();
    assert!(
        !body.contains("private-sentinel") && !body.contains("/work/") && !body.contains("worker")
    );
}

#[test]
fn codex_recovers_archived_paginated_items_without_the_live_index() {
    let dir = tempfile::tempdir().unwrap();
    let roots = paths(dir.path());
    let archive = roots.codex.join("archived_sessions");
    fs::create_dir_all(&archive).unwrap();
    let meta = json!({"type":"session_meta","payload":{"id":"logical","history_mode":"paginated","cwd":"/work/archive","source":"cli"}});
    let msg = json!({"type":"event_msg","timestamp":noon(1),"payload":{"type":"item_completed","item":{"id":"m","type":"userMessage"}}});
    let body = format!("{meta}\n{msg}\n{msg}\n");
    let z = zstd::encode_all(body.as_bytes(), 1).unwrap();
    fs::write(archive.join("physical.jsonl.zst"), z).unwrap();
    let mut scan = Scan::new(day(), false);
    scan.read(&roots);
    let report = scan.finish();
    let p = &report.month[0];
    assert_eq!(p.name, "archive");
    assert_eq!((p.codex.hours[12], p.codex.main_sessions), (1, 1));
}

#[test]
fn historical_cloud_counts_distinct_messages_and_filters_pasted_material() {
    let mut scan = Scan::new(day(), true);
    scan.session(Codex, "child").role = Role::Child;
    for i in 0..4 {
        let client = if i == 3 { Antigravity } else { Codex };
        scan.message(client,"same",noon(if i==3{0}else{250}),||{
            let single=if i==3 {""} else {" Blender"};
            format!("模型 模型 Duet {single}\nhttps://example.com/React \n~~~\nPython\n~~~\nsecret=Gemini\n<private>AI</private>")
        });
        scan.message(Codex, "child", noon(1), || panic!("no subagent text"));
    }
    let c = serde_json::to_value(scan.cloud.unwrap().finish(vec![])).unwrap();
    assert_eq!(c["messages"], 4);
    let words = c["words"].as_array().unwrap();
    assert_eq!(words.len(), 2, "{words:?}");
    assert_eq!(
        (words[0]["text"].as_str(), words[1]["text"].as_str()),
        (Some("Duet"), Some("模型"))
    );
    assert_eq!(words[0]["count"], 4);
    assert_eq!(words[0]["links"], json!([[1, 4]]));
    assert_eq!(words[1]["links"], json!([[0, 4]]));
}

#[test]
fn cloud_offers_more_terms_than_a_single_small_panel_can_display() {
    let mut builder = cloud::Builder::new();
    let labels = "AI Codex Antigravity Duet Gemini ChatGPT OpenAI Claude Google OpenLoops
        Git GitHub Python Java JavaScript TypeScript Vue React Tauri Rust macOS Windows Linux
        Ubuntu Android iOS Docker Markdown LaTeX SQL SQLite API SVG HTML CSS JSON PDF PPT
        Word Excel Blender Unity CUDA GPU CPU SSH CLI MCP UI UX Token Skills Agent Figma
        Vite Node PyTorch Xcode";
    for id in ["a", "a", "b"] {
        builder.add(Codex, id, labels);
    }
    let result = serde_json::to_value(builder.finish(vec![])).unwrap();
    let words = result["words"].as_array().unwrap();
    assert!(words.len() > 50);
    for word in words {
        assert_eq!(word["count"], 3);
        assert_eq!(word["links"].as_array().unwrap().len(), words.len() - 1);
    }
}

#[test]
#[ignore = "read-only local integration check, emits only aggregate counts"]
fn local_totals() {
    let now = std::time::Instant::now();
    let report = usage_insights();
    for rows in [&report.week, &report.month] {
        for c in [true, false] {
            let mut total = Activity::default();
            for row in rows {
                let v = if c { &row.codex } else { &row.antigravity };
                total.tokens += v.tokens + v.child_tokens;
                total.main_sessions += v.main_sessions;
                total.unknown_sessions += v.unknown_sessions;
                total.tools.merge(&v.tools);
                total.tools.merge(&v.child_tools);
                for (i, n) in v.hours.iter().enumerate() {
                    total.hours[i] += n;
                }
            }
            println!(
                "{} {} messages {}, main {}, unknown {}, tokens {}, {:?}",
                report.through,
                c,
                total.hours.iter().sum::<u32>(),
                total.main_sessions,
                total.unknown_sessions,
                total.tokens,
                serde_json::to_string(&total.tools).unwrap()
            );
        }
    }
    println!("aggregate {:?} {:?}", now.elapsed(), report.warnings);
    let now = std::time::Instant::now();
    let cloud = serde_json::to_value(insight_cloud()).unwrap();
    let start = report.through - chrono::Days::new(29);
    let mut ag_total = 0;
    for (_, path) in agy_usage::collect_transcript_files(&agy_usage::agy_brain_roots()) {
        for record in agy_usage::parse_transcript_file(&path).unwrap() {
            let date: NaiveDate = record.date.parse().unwrap();
            if (start..=report.through).contains(&date) {
                ag_total += record.total;
            }
        }
    }
    let cached = report
        .month
        .iter()
        .map(|x| x.antigravity.tokens + x.antigravity.child_tokens)
        .sum::<u64>();
    println!("Antigravity indexed {cached} direct {ag_total}");
    assert_eq!(cached, ag_total);
    println!(
        "cloud {:?} messages {} words {} edges {} warnings {}",
        now.elapsed(),
        cloud["messages"],
        cloud["words"].as_array().unwrap().len(),
        cloud["words"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["links"].as_array().unwrap().len())
            .sum::<usize>(),
        cloud["warnings"]
    );
}
