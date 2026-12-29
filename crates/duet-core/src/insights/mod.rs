//! On-demand usage insights. No message bodies, session keys, paths or tool
//! arguments are serialized to the webview or written into the usage cache.
mod cloud;
mod sources;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use chrono::{DateTime, Local, NaiveDate, Timelike, Utc};
use serde::Serialize;

use crate::{agy_usage, paths, ToolKind};
pub use cloud::WordCloud;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Role {
    Main,
    Child,
    Review,
    #[default]
    Unknown,
}

#[derive(Clone, Default, PartialOrd, Ord, PartialEq, Eq)]
struct Project {
    key: String,
    label: String,
}

#[derive(Default)]
struct Session {
    role: Role,
    project: Project,
    periods: [Activity; 2],
}

#[derive(Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    active_dates: BTreeSet<NaiveDate>,
    hours: [u32; 24],
    main_sessions: u32,
    unknown_sessions: u32,
    tokens: u64,
    child_tokens: u64,
    tools: ToolCounts,
    child_tools: ToolCounts,
}

#[derive(Default, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ToolCounts {
    commands: u32,
    images: u32,
    reads: u32,
    edits: u32,
    mcp: u32,
    web: u32,
    collaboration: u32,
    generation: u32,
    other: u32,
    mcp_failed: u32,
    mcp_named: u32,
}

impl ToolCounts {
    fn merge(&mut self, other: &Self) {
        self.commands += other.commands;
        self.images += other.images;
        self.reads += other.reads;
        self.edits += other.edits;
        self.mcp += other.mcp;
        self.web += other.web;
        self.collaboration += other.collaboration;
        self.generation += other.generation;
        self.other += other.other;
        self.mcp_failed += other.mcp_failed;
        self.mcp_named += other.mcp_named;
    }
}

impl Activity {
    fn merge(&mut self, other: &Self, role: Role) {
        self.active_dates.extend(&other.active_dates);
        for (a, b) in self.hours.iter_mut().zip(other.hours) {
            *a += b;
        }
        if !other.active_dates.is_empty() {
            self.main_sessions += u32::from(role == Role::Main);
            self.unknown_sessions += u32::from(role == Role::Unknown);
        }
        if role == Role::Child {
            self.child_tokens += other.tokens;
            self.child_tools.merge(&other.tools);
        } else {
            self.tokens += other.tokens;
            self.tools.merge(&other.tools);
        }
    }
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectRow {
    name: String,
    codex: Activity,
    antigravity: Activity,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InsightsReport {
    through: NaiveDate,
    week: Vec<ProjectRow>,
    month: Vec<ProjectRow>,
    warnings: Vec<String>,
}

struct Sources {
    codex: PathBuf,
    brains: Vec<PathBuf>,
    cache: PathBuf,
    home: PathBuf,
}

impl Sources {
    fn local() -> Self {
        Self {
            codex: paths::codex_root_dir(),
            brains: agy_usage::agy_brain_roots(),
            cache: paths::duet_db_path(),
            home: paths::home_dir(),
        }
    }
}

struct Scan {
    today: NaiveDate,
    sessions: HashMap<(ToolKind, String), Session>,
    warnings: BTreeSet<String>,
    cloud: Option<cloud::Builder>,
}

impl Scan {
    fn new(today: NaiveDate, words: bool) -> Self {
        Self {
            today,
            sessions: HashMap::new(),
            warnings: BTreeSet::new(),
            cloud: words.then(cloud::Builder::new),
        }
    }

    fn warn(&mut self, message: &str) {
        self.warnings.insert(message.to_owned());
    }

    fn session(&mut self, kind: ToolKind, id: &str) -> &mut Session {
        self.sessions.entry((kind, id.to_owned())).or_default()
    }

    // Two complete local-day windows. The word cloud never passes through these filters.
    fn daily(
        &mut self,
        kind: ToolKind,
        id: &str,
        date: NaiveDate,
        mut update: impl FnMut(&mut Activity),
    ) {
        let age = (self.today - date).num_days();
        if !(1..=30).contains(&age) {
            return;
        }
        let session = self.session(kind, id);
        if session.role == Role::Review {
            return;
        }
        update(&mut session.periods[1]);
        if age <= 7 {
            update(&mut session.periods[0]);
        }
    }

    fn message(
        &mut self,
        kind: ToolKind,
        id: &str,
        when: DateTime<Utc>,
        text: impl FnOnce() -> String,
    ) {
        if matches!(self.session(kind, id).role, Role::Child | Role::Review) {
            return;
        }
        if let Some(cloud) = self.cloud.as_mut() {
            cloud.add(kind, id, &text());
        } else {
            let t = when.with_timezone(&Local);
            self.daily(kind, id, t.date_naive(), |a| {
                a.hours[t.hour() as usize] += 1;
                a.active_dates.insert(t.date_naive());
            });
        }
    }

    fn finish(self) -> InsightsReport {
        let mut grouped = BTreeMap::<Project, [ProjectRow; 2]>::new();
        let empty = Activity::default();
        for ((kind, _), session) in self.sessions {
            // Both windows are subsets of the last 30 days. Keep older workspace
            // names out of the IPC payload, even when they appear in the index.
            if session.role == Role::Review || session.periods[1] == empty {
                continue;
            }
            for (i, activity) in session.periods.iter().enumerate() {
                let label = &session.project.label;
                let row = &mut grouped.entry(session.project.clone()).or_default()[i];
                row.name = if label.is_empty() {
                    "未归属".into()
                } else {
                    label.clone()
                };
                let target = match kind {
                    ToolKind::Codex => &mut row.codex,
                    ToolKind::Antigravity => &mut row.antigravity,
                };
                target.merge(activity, session.role);
            }
        }
        let (week, month) = grouped.into_values().map(|[w, m]| (w, m)).unzip();
        InsightsReport {
            through: self.today.pred_opt().unwrap_or(self.today),
            week,
            month,
            warnings: self.warnings.into_iter().collect(),
        }
    }
}

pub fn usage_insights() -> InsightsReport {
    let mut scan = Scan::new(Local::now().date_naive(), false);
    scan.read(&Sources::local());
    scan.finish()
}

pub fn insight_cloud() -> WordCloud {
    let mut scan = Scan::new(Local::now().date_naive(), true);
    scan.read(&Sources::local());
    scan.cloud
        .take()
        .expect("cloud scan")
        .finish(scan.warnings.into_iter().collect())
}

#[cfg(test)]
mod tests;
