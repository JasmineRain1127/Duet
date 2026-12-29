use super::{Project, Scan, Sources};
use crate::{agy_usage, codex_usage, db::DuetDb, ToolKind};
use chrono::{Days, NaiveDate};
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

mod antigravity;
mod codex;

fn read_only(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(Duration::from_millis(400))?;
    c.execute_batch("PRAGMA query_only=ON; BEGIN DEFERRED")?;
    Ok(c)
}

struct Projects {
    roots: Vec<(PathBuf, Project)>,
    home: PathBuf,
}

impl Projects {
    fn load(db: Option<&Connection>, home: &Path) -> Self {
        let mut roots = Vec::new();
        let project_sql = "SELECT r.path, p.id, p.name
                           FROM project_roots r JOIN projects p ON p.id=r.project_id";
        if let Some(mut stmt) = db.and_then(|c| c.prepare(project_sql).ok()) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    PathBuf::from(r.get::<_, String>(0)?),
                    Project {
                        key: r.get(1)?,
                        label: r.get(2)?,
                    },
                ))
            }) {
                roots.extend(rows.flatten().filter(|(path, _)| path.is_absolute()));
            }
        }
        roots.sort_by_key(|(p, _)| std::cmp::Reverse(p.components().count()));
        Self {
            roots,
            home: home.into(),
        }
    }

    fn resolve(&self, path: &Path, project_id: Option<&str>) -> Project {
        if let Some((_, p)) = self
            .roots
            .iter()
            .find(|(_, p)| Some(p.key.as_str()) == project_id)
        {
            return p.clone();
        }
        if !path.is_absolute()
            || path == self.home
            || path == Path::new("/")
            || path.starts_with("/tmp")
            || path.starts_with("/private/tmp")
        {
            return Project::default();
        }
        let mut matched = self.roots.iter().filter(|(root, _)| path.starts_with(root));
        if let Some((root, p)) = matched.next() {
            return if matched.any(|(r, other)| r == root && other.key != p.key) {
                Project::default()
            } else {
                p.clone()
            };
        }
        if path.starts_with("/var/folders") || path.starts_with("/private/var/folders") {
            return Project::default();
        }
        if path.starts_with(self.home.join("Documents/Codex")) {
            return Project {
                key: "local:temp".into(),
                label: "临时对话".into(),
            };
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') || name.is_empty() {
            return Project::default();
        }
        Project {
            key: format!("dir:{}", path.display()),
            label: name.chars().filter(|c| !c.is_control()).take(72).collect(),
        }
    }
}

impl Scan {
    pub(super) fn read(&mut self, paths: &Sources) {
        let state = read_only(&paths.codex.join("state_5.sqlite")).ok();
        let projects = Projects::load(state.as_ref(), &paths.home);
        let files = codex_usage::collect_rollout_files(&paths.codex);
        let sessions = codex::sessions(self, state.as_ref(), &files, &projects);
        drop(state);
        let agy = agy_usage::collect_transcript_files(&paths.brains);
        antigravity::sessions(self, &paths.brains, &projects);
        if self.cloud.is_none() {
            match DuetDb::usage_reader(&paths.cache) {
                Ok(db) => {
                    if self
                        .indexed_codex(&db, &paths.codex, &files, &sessions)
                        .is_err()
                    {
                        self.warn("Codex 用量索引不可用，请刷新本机数据。");
                    }
                    if self.indexed_antigravity(&db, &agy).is_err() {
                        self.warn("Antigravity 用量索引不可用，请刷新本机数据。");
                    }
                }
                Err(_) => self.warn("本机用量索引尚未就绪，暂只显示可读取的活动。"),
            }
        }
        codex::activity(self, &paths.codex, &files, &sessions);
        antigravity::activity(self, &agy);
    }

    fn indexed_codex(
        &mut self,
        db: &DuetDb,
        root: &Path,
        files: &[PathBuf],
        sessions: &HashMap<String, String>,
    ) -> anyhow::Result<()> {
        let key = root.to_string_lossy();
        let mut cursors = db.codex_archive_cursors(&key)?;
        let live: HashSet<_> = files
            .iter()
            .map(|p| codex_usage::rel_key(root, p))
            .collect();
        cursors.retain(|k, _| live.contains(k));
        let plain = files
            .iter()
            .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
            .filter_map(|p| p.file_name()?.to_str().map(str::to_owned))
            .collect();
        if cursors.len() < live.len() {
            self.warn("部分 Codex 文件尚未索引，刷新后可补齐用量。");
        }
        codex_usage::visit_indexed_records(db, &key, &cursors, &plain, |file, session, row| {
            let Some(date) = row.date.parse::<NaiveDate>().ok() else {
                return;
            };
            let fid = codex::file_id(Path::new(file));
            let id = sessions
                .get(fid)
                .map(String::as_str)
                .unwrap_or(if session.is_empty() { fid } else { session });
            self.daily(ToolKind::Codex, id, date, |a| a.tokens += row.total);
        })
    }

    fn indexed_antigravity(
        &mut self,
        db: &DuetDb,
        files: &[(String, PathBuf)],
    ) -> anyhow::Result<()> {
        let keys: HashMap<_, _> = files
            .iter()
            .map(|(id, p)| (format!("agy:{id}:{}", p.display()), id))
            .collect();
        let start = self.today - Days::new(30);
        let end = self.today - Days::new(1);
        for (key, date, total) in db.agy_session_totals(&start.to_string(), &end.to_string())? {
            if let (Some(id), Ok(d)) = (keys.get(&key), date.parse()) {
                self.daily(ToolKind::Antigravity, id, d, |a| a.tokens += total);
            }
        }
        Ok(())
    }
}

fn unique_project(projects: BTreeSet<Project>) -> Project {
    if projects.len() == 1 {
        projects.into_iter().next().unwrap_or_default()
    } else {
        Project::default()
    }
}
