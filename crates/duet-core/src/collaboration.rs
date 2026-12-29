//! One-way projection of the bridge's atomic progress files. No command,
//! path, session, database or message is accepted from the webview.
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 256 * 1024;
const MAX_PROJECTS: usize = 128;
const MAX_TASKS: usize = 99; // The bridge admits 100 nodes including the epic.

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub projects: Vec<Progress>,
    pub unavailable: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Progress {
    schema: u8,
    project: String,
    project_name: Option<String>,
    goal: String,
    epic: String,
    status: Stage,
    observed_at: DateTime<Utc>,
    verified: usize,
    total: usize,
    #[serde(default)]
    agents: Agents,
    tasks: Vec<Task>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Task {
    id: String,
    title: String,
    status: Stage,
    owner: Option<Owner>,
    review: Option<Review>,
    depends: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Open,
    InProgress,
    Blocked,
    Deferred,
    Closed,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Owner {
    Codex,
    Antigravity,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Review {
    Pending,
    Accepted,
    Changes,
    Paused,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct Agents {
    codex: Activity,
    antigravity: Activity,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Activity {
    Running,
    Idle,
    Approval,
    #[default]
    Unknown,
}

fn valid_title(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 2048 && !s.contains(char::is_control)
}

fn valid_id(id: &str) -> bool {
    id.starts_with("dx-")
        && (4..=80).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
}

impl Progress {
    /// Never turn malformed, inconsistent or foreign data into a green check.
    /// A newly approved task is still pending until its owner actually closes it.
    fn validate(&mut self, key: &str) -> bool {
        if self.schema != 1
            || self.project != key
            || !valid_title(&self.goal)
            || !valid_id(&self.epic)
            || !matches!(self.status, Stage::Open | Stage::InProgress | Stage::Closed)
            || self.total != self.tasks.len()
            || self.total > MAX_TASKS
            || self
                .project_name
                .as_ref()
                .is_some_and(|s| !valid_title(s) || s.contains(['/', '\\']))
        {
            return false;
        }
        let mut ids = HashSet::new();
        let mut verified = 0;
        for task in &self.tasks {
            if !valid_id(&task.id)
                || task.id == self.epic
                || !ids.insert(task.id.as_str())
                || !valid_title(&task.title)
                || task.depends.len() >= self.total
                || (task.owner.is_none()
                    && (task.status == Stage::InProgress || task.review.is_some()))
            {
                return false;
            }
            if task.status == Stage::Closed {
                if task.review != Some(Review::Accepted) {
                    return false;
                }
                verified += 1;
            }
        }
        if self.verified != verified || (self.status == Stage::Closed && verified != self.total) {
            return false;
        }

        // Keep the bridge order among peers but put prerequisites before their dependants.
        // The graph size is bounded. Unresolved IDs and cycles both fail closed.
        let mut sorted = Vec::with_capacity(self.total);
        let mut seen = HashSet::new();
        while !self.tasks.is_empty() {
            let Some(index) = self
                .tasks
                .iter()
                .position(|task| task.depends.iter().all(|d| seen.contains(d)))
            else {
                return false;
            };
            let task = self.tasks.remove(index);
            seen.insert(task.id.clone());
            sorted.push(task);
        }
        self.tasks = sorted;
        true
    }
}

fn directory(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(io::ErrorKind::InvalidData.into()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn read_project(dir: &Path, key: &str) -> io::Result<Option<Progress>> {
    let view = dir.join("view");
    if !directory(dir)? || !directory(&view)? {
        return Ok(None);
    }
    let path = view.join("progress.json");
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut buf = Vec::new();
    fs::File::open(&path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // Decode only the public fields. Never forward arbitrary JSON from disk.
    let mut data: Progress = serde_json::from_slice(&buf)?;
    if !data.validate(key) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(data))
}

fn projects_root(base: &Path) -> io::Result<Option<PathBuf>> {
    let root = base.join("projects");
    Ok((directory(base)? && directory(&root)?).then_some(root))
}

fn bridge_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|p| p.join("Library/Application Support/DuetBridge"))
}

/// Watch only the directory containing projects, without creating it on first use.
pub fn watch_root() -> Option<PathBuf> {
    projects_root(&bridge_dir()?).ok().flatten()
}

fn scan(base: &Path) -> io::Result<Report> {
    let mut report = Report::default();
    let Some(root) = projects_root(base)? else {
        return Ok(report);
    };
    let mut count = 0;
    for item in fs::read_dir(root)? {
        let Ok(entry) = item else {
            report.unavailable = true;
            continue;
        };
        let name = entry.file_name();
        let Some(key) = name.to_str() else { continue };
        if key.len() != 24
            || !key
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            continue;
        }
        count += 1;
        if count > MAX_PROJECTS {
            report.unavailable = true;
            break;
        }
        match read_project(&entry.path(), key) {
            Ok(Some(data)) => report.projects.push(data),
            Ok(None) => (),
            Err(_) => report.unavailable = true,
        }
    }
    report.projects.sort_by(|a, b| {
        b.observed_at
            .cmp(&a.observed_at)
            .then_with(|| a.project.cmp(&b.project))
    });
    Ok(report)
}

pub fn read_progress() -> Report {
    bridge_dir()
        .and_then(|base| scan(&base).ok())
        .unwrap_or(Report {
            projects: Vec::new(),
            unavailable: true,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use tempfile::tempdir;

    const A: &str = "0123456789abcdef01234567";
    const B: &str = "76543210fedcba9876543210";

    fn fixture(key: &str) -> Value {
        json!({
            "schema":1, "project":key, "goal":"协作空间", "epic":"dx-001",
            "observed_at":"2026-12-29T10:00:00+08:00", "status":"open",
            "verified":1, "total":2,
            "tasks":[
                {"id":"dx-003","title":"界面","status":"in_progress","review":"accepted",
                 "owner":"antigravity","depends":["dx-002"]},
                {"id":"dx-002","title":"接口","status":"closed","review":"accepted",
                 "owner":"codex","depends":[]}
            ]
        })
    }

    fn publish(base: &Path, key: &str, value: Value) -> PathBuf {
        let dir = base.join("projects").join(key).join("view");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("progress.json");
        let tmp = dir.join(".next");
        fs::write(&tmp, value.to_string()).unwrap();
        fs::rename(tmp, &path).unwrap();
        path
    }

    #[test]
    fn first_run_does_not_create_a_bridge_or_touch_history() {
        let root = tempdir().unwrap();
        let history = root.path().join(".duet/rooms/old/transcript.jsonl");
        fs::create_dir_all(history.parent().unwrap()).unwrap();
        fs::write(&history, "historical content").unwrap();
        let base = root.path().join("DuetBridge");
        assert!(scan(&base).unwrap().projects.is_empty());
        assert!(!base.exists());
        let path = publish(&base, A, fixture(A));
        let before = path.metadata().unwrap().modified().unwrap();
        fs::write(path.with_file_name("old-graph.json"), "not a snapshot").unwrap();
        let report = scan(&base).unwrap();
        assert!(!report.unavailable);
        assert_eq!(report.projects.len(), 1);
        assert_eq!(path.metadata().unwrap().modified().unwrap(), before);
        assert_eq!(fs::read_to_string(history).unwrap(), "historical content");
    }

    #[test]
    fn legacy_data_is_ordered_and_only_public_fields_leave_rust() {
        let root = tempdir().unwrap();
        let mut data = fixture(A);
        data["thread_id"] = json!("secret-thread");
        data["tasks"][0]["proof"] = json!("secret-proof");
        data["tasks"][0]["notes"] = json!("secret-transcript");
        publish(root.path(), A, data);
        let report = scan(root.path()).unwrap();
        let projected = serde_json::to_value(&report).unwrap();
        let p = &projected["projects"][0];
        assert!(!projected.to_string().contains("secret"));
        assert_eq!(p["agents"]["codex"], "unknown");
        assert!(p["project_name"].is_null());
        assert_eq!(p["tasks"][0]["id"], "dx-002");
        assert_eq!(p["verified"], 1);
        assert_eq!(p["total"], 2);
    }

    #[test]
    fn updates_can_reopen_work_and_expand_the_scope() {
        let root = tempdir().unwrap();
        let mut data = fixture(A);
        data["project_name"] = json!("Duet");
        data["agents"] = json!({"codex":"approval","antigravity":"running","log":"secret"});
        publish(root.path(), A, data.clone());
        let before = scan(root.path()).unwrap();
        assert_eq!(before.projects[0].verified, 1);
        assert!(!serde_json::to_string(&before).unwrap().contains("secret"));
        data["verified"] = json!(0);
        data["total"] = json!(3);
        data["tasks"][1]["status"] = json!("in_progress");
        data["tasks"][1]["review"] = json!("changes");
        data["tasks"][0]["review"] = json!("paused");
        data["tasks"].as_array_mut().unwrap().push(json!({
            "id":"dx-004","title":"重验","status":"open","owner":null,"review":null,"depends":["dx-003"]
        }));
        publish(root.path(), A, data);
        let after = scan(root.path()).unwrap();
        assert_eq!(
            (after.projects[0].verified, after.projects[0].total),
            (0, 3)
        );
    }

    #[test]
    fn a_damaged_project_does_not_hide_the_others() {
        let root = tempdir().unwrap();
        let mut old = fixture(A);
        old["observed_at"] = json!("2025-01-01T00:00:00Z");
        publish(root.path(), A, old);
        let b = publish(root.path(), B, fixture(B));
        assert_eq!(scan(root.path()).unwrap().projects[0].project, B);
        for bytes in [b"partial".to_vec(), vec![b' '; MAX_BYTES as usize + 1]] {
            fs::write(&b, bytes).unwrap();
            let report = scan(root.path()).unwrap();
            assert!(report.unavailable);
            assert_eq!(report.projects.len(), 1);
            assert_eq!(report.projects[0].project, A);
        }
    }

    #[test]
    fn rejects_foreign_snapshots_and_inconsistent_completions() {
        let root = tempdir().unwrap();
        for (path, replacement) in [
            ("/schema", json!(2)),
            ("/project", json!(B)),
            ("/observed_at", json!("oops")),
            ("/tasks/1/id", json!("dx-003")),
            ("/tasks/1/owner", json!("codex-private")),
            ("/tasks/1/depends", json!(["dx-003"])),
            ("/tasks/0/depends", json!(["dx-999"])),
            ("/status", json!("closed")),
            ("/total", json!(3)),
            ("/verified", json!(2)),
        ] {
            let mut data = fixture(A);
            *data.pointer_mut(path).unwrap() = replacement;
            publish(root.path(), A, data);
            let report = scan(root.path()).unwrap();
            assert!(report.unavailable && report.projects.is_empty(), "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_links_at_project_view_and_file_boundaries() {
        use std::os::unix::fs::symlink;
        for level in 0..=2 {
            let root = tempdir().unwrap();
            let path = publish(root.path(), A, fixture(A));
            let item = path.ancestors().nth(level).unwrap();
            let outside = root.path().join("elsewhere");
            fs::rename(item, &outside).unwrap();
            symlink(&outside, item).unwrap();
            let report = scan(root.path()).unwrap();
            assert!(report.unavailable && report.projects.is_empty());
        }
    }
}
