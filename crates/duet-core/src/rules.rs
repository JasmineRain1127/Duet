use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::backup::backup_path_into;
use crate::models::ToolKind;
use crate::paths::{agy_rules_dir, codex_agents_md_path, duet_backups_dir};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleFile {
    pub filename: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesPair {
    pub codex_path: String,
    pub codex_content: String,
    pub agy_files: Vec<RuleFile>,
    pub selected_agy_file: String,
    pub agy_path: String,
    pub agy_content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiffKind {
    Equal,
    Removed,
    Added,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: DiffKind,
    pub left_line: Option<usize>,
    pub right_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct RulesPaths {
    pub codex_agents: PathBuf,
    pub agy_rules_dir: PathBuf,
    pub backups: PathBuf,
}

impl Default for RulesPaths {
    fn default() -> Self {
        Self {
            codex_agents: codex_agents_md_path(),
            agy_rules_dir: agy_rules_dir(),
            backups: duet_backups_dir(),
        }
    }
}

pub fn load_rules(paths: &RulesPaths, agy_filename: Option<&str>) -> anyhow::Result<RulesPair> {
    let codex_content = match fs::read_to_string(&paths.codex_agents) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };

    let mut agy_files: Vec<RuleFile> = Vec::new();
    if let Ok(entries) = fs::read_dir(&paths.agy_rules_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("md") {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    agy_files.push(RuleFile {
                        filename: name.to_string(),
                        path: p.to_string_lossy().to_string(),
                    });
                }
            }
        }
    }
    agy_files.sort_by(|a, b| a.filename.cmp(&b.filename));

    let selected = agy_filename
        .filter(|f| is_safe_filename(f))
        .map(str::to_string)
        .unwrap_or_else(|| {
            if agy_files.iter().any(|f| f.filename == "GEMINI.md") {
                "GEMINI.md".to_string()
            } else {
                agy_files
                    .first()
                    .map(|f| f.filename.clone())
                    .unwrap_or_else(|| "GEMINI.md".to_string())
            }
        });

    let agy_path = paths.agy_rules_dir.join(&selected);
    let agy_content = match fs::read_to_string(&agy_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };

    if !agy_files.iter().any(|f| f.filename == selected) {
        agy_files.insert(
            0,
            RuleFile {
                filename: selected.clone(),
                path: agy_path.to_string_lossy().to_string(),
            },
        );
    }

    Ok(RulesPair {
        codex_path: paths.codex_agents.to_string_lossy().to_string(),
        codex_content,
        agy_files,
        selected_agy_file: selected,
        agy_path: agy_path.to_string_lossy().to_string(),
        agy_content,
    })
}

pub fn save_rule(
    paths: &RulesPaths,
    tool: ToolKind,
    filename: Option<&str>,
    content: &str,
) -> anyhow::Result<()> {
    let target = match tool {
        ToolKind::Codex => paths.codex_agents.clone(),
        ToolKind::Antigravity => {
            let fname = filename.unwrap_or("GEMINI.md");
            if !is_safe_filename(fname) {
                anyhow::bail!("非法的规则文件名: {fname}");
            }
            paths.agy_rules_dir.join(fname)
        }
    };

    backup_path_into(
        &paths.backups,
        &target,
        &format!("rule-{}", tool.as_str()),
    )?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = target.with_extension("tmp.duet");
    fs::write(&tmp, content)?;
    fs::rename(&tmp, &target)?;
    Ok(())
}

pub fn compute_line_diff(left: &str, right: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = left.lines().collect();
    let b: Vec<&str> = right.lines().collect();
    let m = a.len();
    let n = b.len();

    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    let mut out = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < m && j < n {
        if a[i] == b[j] {
            out.push(DiffLine {
                kind: DiffKind::Equal,
                left_line: Some(i + 1),
                right_line: Some(j + 1),
                text: a[i].to_string(),
            });
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            out.push(DiffLine {
                kind: DiffKind::Removed,
                left_line: Some(i + 1),
                right_line: None,
                text: a[i].to_string(),
            });
            i += 1;
        } else {
            out.push(DiffLine {
                kind: DiffKind::Added,
                left_line: None,
                right_line: Some(j + 1),
                text: b[j].to_string(),
            });
            j += 1;
        }
    }
    while i < m {
        out.push(DiffLine {
            kind: DiffKind::Removed,
            left_line: Some(i + 1),
            right_line: None,
            text: a[i].to_string(),
        });
        i += 1;
    }
    while j < n {
        out.push(DiffLine {
            kind: DiffKind::Added,
            left_line: None,
            right_line: Some(j + 1),
            text: b[j].to_string(),
        });
        j += 1;
    }
    out
}

fn is_safe_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && name.ends_with(".md")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn loads_saves_with_backup_and_computes_diff() {
        let tmp = tempdir().unwrap();
        let paths = RulesPaths {
            codex_agents: tmp.path().join("codex/AGENTS.md"),
            agy_rules_dir: tmp.path().join("gemini/rules"),
            backups: tmp.path().join("duet/backups"),
        };
        fs::create_dir_all(paths.codex_agents.parent().unwrap()).unwrap();
        fs::create_dir_all(&paths.agy_rules_dir).unwrap();
        fs::write(&paths.codex_agents, "line1\nold_codex\n").unwrap();
        fs::write(paths.agy_rules_dir.join("GEMINI.md"), "line1\nagy_line\n").unwrap();

        let pair = load_rules(&paths, None).unwrap();
        assert_eq!(pair.selected_agy_file, "GEMINI.md");
        assert!(pair.codex_content.contains("old_codex"));
        assert!(pair.agy_content.contains("agy_line"));

        save_rule(&paths, ToolKind::Codex, None, "line1\nnew_codex\n").unwrap();
        assert!(!crate::backup::list_backups_in(&paths.backups).is_empty());
        assert_eq!(
            fs::read_to_string(&paths.codex_agents).unwrap(),
            "line1\nnew_codex\n"
        );

        let diff = compute_line_diff("a\nb\nc", "a\nx\nc\nd");
        assert!(diff.iter().any(|l| l.kind == DiffKind::Removed && l.text == "b"));
        assert!(diff.iter().any(|l| l.kind == DiffKind::Added && l.text == "x"));
        assert!(diff.iter().any(|l| l.kind == DiffKind::Added && l.text == "d"));
    }
}
