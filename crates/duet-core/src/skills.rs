// Ported from farion1231/cc-switch src-tauri/src/services/skill/sync.rs@92d69a079f263b57784614626186cc32ea881e9d (MIT)

pub mod discovery;
mod share;
pub use share::{set_shared, ShareReport};

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::backup::{backup_path_into, copy_dir_recursive};
use crate::models::ToolKind;
use crate::paths::{
    agy_plugins_dir, agy_skills_dir, codex_plugins_dir, codex_skills_dir, duet_backups_dir,
    duet_skills_dir,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SkillSyncStatus {
    LinkedToSsot,
    LocalCopySame,
    LocalCopyDiffers,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub in_ssot: bool,
    pub ssot_hash: Option<String>,
    pub codex_status: SkillSyncStatus,
    pub codex_hash: Option<String>,
    pub agy_status: SkillSyncStatus,
    pub agy_hash: Option<String>,
    pub has_conflict: bool,
    pub duplicate_codex: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSkillEntry {
    pub tool: ToolKind,
    pub plugin_name: String,
    pub id: String,
    pub name: String,
    pub description: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillsInventory {
    pub user_skills: Vec<SkillEntry>,
    pub plugin_skills: Vec<PluginSkillEntry>,
    pub ssot_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportAllReport {
    pub imported: Vec<String>,
    pub conflicts: Vec<String>,
    pub backup_dir: String,
}

#[derive(Debug, Clone)]
pub struct SkillsDirs {
    pub ssot: PathBuf,
    pub codex: PathBuf,
    pub legacy_codex: PathBuf,
    pub agy: PathBuf,
    pub codex_plugins: PathBuf,
    pub agy_plugins: PathBuf,
    pub backups: PathBuf,
}

impl Default for SkillsDirs {
    fn default() -> Self {
        Self {
            ssot: duet_skills_dir(),
            codex: crate::paths::home_dir().join(".agents/skills"),
            legacy_codex: codex_skills_dir(),
            agy: agy_skills_dir(),
            codex_plugins: codex_plugins_dir(),
            agy_plugins: agy_plugins_dir(),
            backups: duet_backups_dir(),
        }
    }
}

impl SkillsDirs {
    // Never move an existing installation as a side effect of discovery.
    fn duplicate(&self, id: &str) -> bool {
        fs::symlink_metadata(self.codex.join(id)).is_ok()
            && fs::symlink_metadata(self.legacy_codex.join(id)).is_ok()
    }
    fn codex_path(&self, id: &str) -> PathBuf {
        let legacy = self.legacy_codex.join(id);
        if fs::symlink_metadata(&legacy).is_ok() {
            legacy
        } else {
            self.codex.join(id)
        }
    }
    fn check_id(&self, id: &str) -> anyhow::Result<()> {
        validate_skill_id(id)?;
        anyhow::ensure!(
            !self.duplicate(id),
            "两个 Codex 目录存在同名项目，请先手动核对"
        );
        Ok(())
    }
}

struct ObservedSkill {
    name: String,
    description: String,
    hash: String,
    is_symlink_to_ssot: bool,
}

pub fn scan_skills(dirs: &SkillsDirs) -> anyhow::Result<SkillsInventory> {
    let ssot_map = scan_user_root(&dirs.ssot, None);
    let mut codex_map = scan_user_root(&dirs.codex, Some(&dirs.ssot));
    codex_map.extend(scan_user_root(&dirs.legacy_codex, Some(&dirs.ssot)));
    let agy_map = scan_user_root(&dirs.agy, Some(&dirs.ssot));

    let mut all_ids = BTreeSet::new();
    all_ids.extend(ssot_map.keys().cloned());
    all_ids.extend(codex_map.keys().cloned());
    all_ids.extend(agy_map.keys().cloned());

    let mut user_skills = Vec::new();
    for id in all_ids {
        let ssot = ssot_map.get(&id);
        let codex = codex_map.get(&id);
        let agy = agy_map.get(&id);

        let ssot_hash = ssot.map(|s| s.hash.clone());
        let codex_hash = codex.map(|s| s.hash.clone());
        let agy_hash = agy.map(|s| s.hash.clone());

        let codex_status = resolve_status(codex, ssot_hash.as_deref());
        let agy_status = resolve_status(agy, ssot_hash.as_deref());

        let duplicate_codex = dirs.duplicate(&id);
        let has_conflict = duplicate_codex
            || [ssot, codex, agy]
                .into_iter()
                .flatten()
                .any(|x| x.hash.is_empty())
            || match (&ssot_hash, &codex_hash, &agy_hash) {
                (Some(_), _, _) => {
                    codex_status == SkillSyncStatus::LocalCopyDiffers
                        || agy_status == SkillSyncStatus::LocalCopyDiffers
                }
                (None, Some(ch), Some(ah)) => ch != ah,
                _ => false,
            };

        let meta_src = ssot.or(codex).or(agy);
        let name = meta_src
            .map(|s| s.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| id.clone());
        let description = meta_src.map(|s| s.description.clone()).unwrap_or_default();

        user_skills.push(SkillEntry {
            id,
            name,
            description,
            in_ssot: ssot.is_some(),
            ssot_hash,
            codex_status,
            codex_hash,
            agy_status,
            agy_hash,
            has_conflict,
            duplicate_codex,
        });
    }

    let mut plugin_skills = Vec::new();
    collect_plugin_skills(ToolKind::Antigravity, &dirs.agy_plugins, &mut plugin_skills);
    collect_plugin_skills(ToolKind::Codex, &dirs.codex_plugins, &mut plugin_skills);
    plugin_skills.sort_by(|a, b| {
        a.tool
            .as_str()
            .cmp(b.tool.as_str())
            .then_with(|| a.plugin_name.cmp(&b.plugin_name))
            .then_with(|| a.id.cmp(&b.id))
    });

    Ok(SkillsInventory {
        user_skills,
        plugin_skills,
        ssot_dir: dirs.ssot.to_string_lossy().to_string(),
    })
}

pub fn import_skill_to_ssot(
    dirs: &SkillsDirs,
    id: &str,
    preferred_source: ToolKind,
) -> anyhow::Result<()> {
    dirs.check_id(id)?;
    let source_dir = match preferred_source {
        ToolKind::Codex => dirs.codex_path(id),
        ToolKind::Antigravity => dirs.agy.join(id),
    };
    if !source_dir.join("SKILL.md").is_file() {
        anyhow::bail!(
            "{} 中不存在有效 skill `{id}`",
            preferred_source.display_name()
        );
    }

    let ssot_dest = dirs.ssot.join(id);
    if is_symlink_to(&source_dir, &ssot_dest) {
        return Ok(());
    }
    anyhow::ensure!(
        !source_dir.is_symlink() && !ssot_dest.is_symlink(),
        "已有外部链接，无法安全接管"
    );
    if fs::symlink_metadata(&ssot_dest).is_ok() {
        anyhow::ensure!(
            ssot_dest.join("SKILL.md").is_file(),
            "共享库中已有同名非技能目录"
        );
        backup_path_into(&dirs.backups, &ssot_dest, &format!("skill-ssot-{id}"))?;
    }
    backup_path_into(
        &dirs.backups,
        &dirs.codex_path(id),
        &format!("skill-codex-{id}"),
    )?;
    backup_path_into(
        &dirs.backups,
        &dirs.agy.join(id),
        &format!("skill-agy-{id}"),
    )?;

    publish_copy(&source_dir, &ssot_dest)?;
    // Replace preferred_source with symlink to SSOT
    replace_with_symlink(&ssot_dest, &source_dir)?;
    Ok(())
}

pub fn import_all_skills_to_ssot(dirs: &SkillsDirs) -> anyhow::Result<ImportAllReport> {
    fs::create_dir_all(&dirs.ssot)?;
    let inv = scan_skills(dirs)?;
    let mut imported = Vec::new();
    let mut conflicts = Vec::new();

    for entry in inv.user_skills {
        if entry.has_conflict || dirs.check_id(&entry.id).is_err() {
            conflicts.push(entry.id);
            continue;
        }

        let id = &entry.id;
        let mut targets = Vec::new();
        if entry.codex_status != SkillSyncStatus::Missing {
            targets.push(ToolKind::Codex);
        }
        if entry.agy_status != SkillSyncStatus::Missing {
            targets.push(ToolKind::Antigravity);
        }
        if targets.is_empty() {
            continue;
        }
        share::apply(dirs, id, &targets, true, None, None)?;
        if !entry.in_ssot {
            imported.push(id.clone());
        }
    }

    Ok(ImportAllReport {
        imported,
        conflicts,
        backup_dir: dirs.backups.to_string_lossy().to_string(),
    })
}

pub fn toggle_skill_for_tool(
    dirs: &SkillsDirs,
    id: &str,
    tool: ToolKind,
    enabled: bool,
) -> anyhow::Result<()> {
    share::apply(dirs, id, &[tool], enabled, None, None)
}

pub fn read_skill_markdown(
    dirs: &SkillsDirs,
    id: &str,
    source: Option<ToolKind>,
) -> anyhow::Result<String> {
    validate_skill_id(id)?;
    let path = match source {
        Some(ToolKind::Codex) => dirs.codex_path(id).join("SKILL.md"),
        Some(ToolKind::Antigravity) => dirs.agy.join(id).join("SKILL.md"),
        None => {
            let ssot = dirs.ssot.join(id).join("SKILL.md");
            if ssot.is_file() {
                ssot
            } else if dirs.codex_path(id).join("SKILL.md").is_file() {
                dirs.codex_path(id).join("SKILL.md")
            } else {
                dirs.agy.join(id).join("SKILL.md")
            }
        }
    };
    Ok(fs::read_to_string(&path)?)
}

fn validate_skill_id(id: &str) -> anyhow::Result<()> {
    if id.is_empty()
        || id.starts_with('.')
        || id.contains('/')
        || id.contains('\\')
        || id.contains("..")
    {
        anyhow::bail!("非法的 skill 名称: {id}");
    }
    Ok(())
}

fn resolve_status(observed: Option<&ObservedSkill>, ssot_hash: Option<&str>) -> SkillSyncStatus {
    let Some(obs) = observed else {
        return SkillSyncStatus::Missing;
    };
    if obs.is_symlink_to_ssot {
        return SkillSyncStatus::LinkedToSsot;
    }
    match ssot_hash {
        Some(sh) if sh == obs.hash => SkillSyncStatus::LocalCopySame,
        Some(_) => SkillSyncStatus::LocalCopyDiffers,
        None => SkillSyncStatus::LocalCopySame,
    }
}

fn scan_user_root(root: &Path, ssot_root: Option<&Path>) -> BTreeMap<String, ObservedSkill> {
    let mut map = BTreeMap::new();
    let Ok(entries) = fs::read_dir(root) else {
        return map;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let skill_md = path.join("SKILL.md");
        if !skill_md.is_file() {
            continue;
        }
        let (parsed_name, description) = parse_skill_frontmatter(&skill_md, &name);
        let is_symlink_to_ssot = ssot_root.is_some_and(|sr| is_symlink_to(&path, &sr.join(&name)));
        let hash = if path.is_symlink() && !is_symlink_to_ssot {
            String::new()
        } else {
            hash_dir(&path).unwrap_or_default()
        };
        map.insert(
            name,
            ObservedSkill {
                name: parsed_name,
                description,
                hash,
                is_symlink_to_ssot,
            },
        );
    }
    map
}

fn is_symlink_to(path: &Path, target: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_symlink() {
        return false;
    }
    match (path.canonicalize(), target.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

// Stage changes next to the destination so a failed copy or link leaves the original in place.
fn publish(dest: &Path, prepare: impl FnOnce(&Path) -> anyhow::Result<()>) -> anyhow::Result<()> {
    let parent = dest
        .parent()
        .ok_or_else(|| anyhow::anyhow!("路径缺少父目录"))?;
    fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".duet-")
        .tempdir_in(parent)?;
    let next = stage.path().join("next");
    prepare(&next)?;
    let old = stage.path().join("old");
    let replaced = fs::symlink_metadata(dest).is_ok();
    if replaced {
        fs::rename(dest, &old)?;
    }
    if let Err(err) = fs::rename(&next, dest) {
        if replaced && fs::rename(&old, dest).is_err() {
            anyhow::bail!(
                "还原失败，原文件保存在 {}",
                stage.keep().join("old").display()
            );
        }
        return Err(err.into());
    }
    Ok(())
}

fn publish_copy(src: &Path, dest: &Path) -> anyhow::Result<()> {
    let expected = hash_dir(src)?;
    publish(dest, |next| {
        copy_dir_recursive(src, next)?;
        anyhow::ensure!(hash_dir(next)? == expected, "复制校验失败，已保留原文件");
        Ok(())
    })
}

fn replace_with_symlink(ssot_dir: &Path, dest: &Path) -> anyhow::Result<()> {
    if is_symlink_to(dest, ssot_dir) {
        return Ok(());
    }
    anyhow::ensure!(!dest.is_symlink(), "外部链接已保留");
    if dest.exists() {
        anyhow::ensure!(
            hash_dir(dest)? == hash_dir(ssot_dir)?,
            "源文件已发生变化，请重新核对"
        );
    }
    publish(dest, |next| {
        #[cfg(unix)]
        std::os::unix::fs::symlink(ssot_dir, next)?;
        #[cfg(windows)]
        if std::os::windows::fs::symlink_dir(ssot_dir, next).is_err() {
            copy_dir_recursive(ssot_dir, next)?;
        }
        Ok(())
    })
}

pub fn install_local_skill(
    dirs: &SkillsDirs,
    folder: &Path,
    targets: &[ToolKind],
) -> anyhow::Result<String> {
    anyhow::ensure!(
        folder.is_absolute() && folder.join("SKILL.md").is_file(),
        "请选择包含 SKILL.md 的本地文件夹"
    );
    let src = folder.canonicalize()?;
    let id = src.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    dirs.check_id(id)?;
    anyhow::ensure!(!targets.is_empty(), "请选择安装位置");
    for root in [&dirs.ssot, &dirs.codex, &dirs.legacy_codex, &dirs.agy] {
        anyhow::ensure!(
            fs::symlink_metadata(root.join(id)).is_err(),
            "已有同名项目，请从工具库管理"
        );
        anyhow::ensure!(
            !root.starts_with(&src) && !src.starts_with(root),
            "请从工具库外部导入文件夹"
        );
    }
    share::apply(dirs, id, targets, true, Some(&src), None)?;
    Ok(id.to_string())
}

pub fn detach_skill(dirs: &SkillsDirs, id: &str, tool: ToolKind) -> anyhow::Result<()> {
    dirs.check_id(id)?;
    let src = dirs.ssot.join(id);
    let dest = match tool {
        ToolKind::Codex => dirs.codex_path(id),
        ToolKind::Antigravity => dirs.agy.join(id),
    };
    anyhow::ensure!(is_symlink_to(&dest, &src), "此端未使用共享版本");
    publish_copy(&src, &dest)
}

fn remove_path(path: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    fs::remove_file(path)?;
    #[cfg(windows)]
    if fs::remove_dir(path).is_err() {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn hash_dir(dir: &Path) -> anyhow::Result<String> {
    let mut files = Vec::new();
    collect_files_rel(dir, dir, &mut files)?;
    files.sort();

    let mut hasher = Sha256::new();
    for (rel, full) in files {
        hasher.update(rel.as_bytes());
        hasher.update([0u8]);
        let data = fs::read(&full)?;
        hasher.update((data.len() as u64).to_le_bytes());
        hasher.update(&data);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn collect_files_rel(
    base: &Path,
    cur: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> anyhow::Result<()> {
    for entry in fs::read_dir(cur)? {
        let entry = entry?;
        let fname = entry.file_name();
        if fname == ".DS_Store" {
            continue;
        }
        anyhow::ensure!(
            fname != ".git",
            "技能目录包含独立 Git 仓库，请保留原目录并单独导入技能文件"
        );
        let path = entry.path();
        anyhow::ensure!(!path.is_symlink(), "技能目录含嵌套链接，请先手动核对");
        if path.is_dir() {
            collect_files_rel(base, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
}

fn collect_plugin_skills(tool: ToolKind, plugins_root: &Path, out: &mut Vec<PluginSkillEntry>) {
    if !plugins_root.is_dir() {
        return;
    }
    let mut skill_files = Vec::new();
    find_skill_md_files(plugins_root, 0, 7, &mut skill_files);
    for skill_md in skill_files {
        let Some(skill_dir) = skill_md.parent() else {
            continue;
        };
        let id = skill_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let plugin_name = infer_plugin_name(plugins_root, skill_dir);
        let (name, description) = parse_skill_frontmatter(&skill_md, &id);
        out.push(PluginSkillEntry {
            tool,
            plugin_name,
            id,
            name,
            description,
            path: skill_dir.to_string_lossy().to_string(),
        });
    }
}

fn find_skill_md_files(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            find_skill_md_files(&path, depth + 1, max_depth, out);
        } else if name_str == "SKILL.md" {
            out.push(path);
        }
    }
}

fn infer_plugin_name(plugins_root: &Path, skill_dir: &Path) -> String {
    let rel = skill_dir.strip_prefix(plugins_root).unwrap_or(skill_dir);
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    // Typical patterns:
    //   <plugin>/skills/<skill>
    //   cache/<marketplace>/<plugin>/<version>/skills/<skill>
    if parts.first().map(String::as_str) == Some("cache") && parts.len() >= 4 {
        return parts[2].clone();
    }
    parts
        .first()
        .cloned()
        .unwrap_or_else(|| "plugin".to_string())
}

fn parse_skill_frontmatter(skill_md: &Path, fallback_id: &str) -> (String, String) {
    let Ok(raw) = fs::read_to_string(skill_md) else {
        return (fallback_id.to_string(), String::new());
    };
    let lines: Vec<&str> = raw.lines().collect();
    if lines.first().map(|l| l.trim()) != Some("---") {
        return (fallback_id.to_string(), String::new());
    }

    let mut name: Option<String> = None;
    let mut description_lines: Vec<String> = Vec::new();
    let mut in_desc = false;

    for line in lines.iter().skip(1) {
        let trimmed = line.trim();
        if trimmed == "---" {
            break;
        }
        if in_desc {
            if line.starts_with(' ') || line.starts_with('\t') {
                if !trimmed.is_empty() {
                    description_lines.push(trimmed.to_string());
                }
                continue;
            } else {
                in_desc = false;
            }
        }
        if let Some(rest) = trimmed.strip_prefix("name:") {
            let val = strip_quotes(rest.trim());
            if !val.is_empty() {
                name = Some(val.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("description:") {
            let val = rest.trim();
            if matches!(val, ">-" | ">" | "|" | "|-") {
                in_desc = true;
            } else {
                let cleaned = strip_quotes(val);
                if !cleaned.is_empty() {
                    description_lines.push(cleaned.to_string());
                }
            }
        }
    }

    (
        name.unwrap_or_else(|| fallback_id.to_string()),
        description_lines.join(" "),
    )
}

fn strip_quotes(s: &str) -> &str {
    let s = s.trim();
    if (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn write_skill(root: &Path, id: &str, body: &str) {
        let dir = root.join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {id}\ndescription: >-\n  desc for {id}\n---\n{body}\n"),
        )
        .unwrap();
    }

    fn fixture(root: &Path) -> SkillsDirs {
        SkillsDirs {
            ssot: root.join("duet/skills"),
            codex: root.join("codex/skills"),
            legacy_codex: root.join("legacy/skills"),
            agy: root.join("gemini/skills"),
            codex_plugins: root.join("codex/plugins"),
            agy_plugins: root.join("gemini/plugins"),
            backups: root.join("duet/backups"),
        }
    }

    #[test]
    fn personal_and_legacy_are_discovered_and_duplicate_writes_are_blocked() {
        let tmp = tempdir().unwrap();
        let d = fixture(tmp.path());
        write_skill(&d.legacy_codex, "old", "previous");
        write_skill(&d.codex, "new", "modern");
        assert_eq!(scan_skills(&d).unwrap().user_skills.len(), 2);
        assert!(read_skill_markdown(&d, "old", Some(ToolKind::Codex))
            .unwrap()
            .contains("previous"));
        write_skill(&d.codex, "old", "second");
        assert!(scan_skills(&d)
            .unwrap()
            .user_skills
            .iter()
            .any(|e| e.duplicate_codex && e.has_conflict));
        assert!(toggle_skill_for_tool(&d, "old", ToolKind::Antigravity, true).is_err());
        assert!(import_skill_to_ssot(&d, "old", ToolKind::Codex).is_err());
        assert_eq!(
            import_all_skills_to_ssot(&d).unwrap().conflicts,
            vec!["old"]
        );
        assert!(!d.legacy_codex.join("old").is_symlink());
        assert!(!d.codex.join("old").is_symlink());
    }

    #[test]
    fn local_install_share_detach_and_remove_are_reversible() {
        let tmp = tempdir().unwrap();
        let d = fixture(tmp.path());
        write_skill(tmp.path(), "demo", "original");
        let src = tmp.path().join("demo");
        let targets = [ToolKind::Codex, ToolKind::Antigravity];
        install_local_skill(&d, &src, &targets).unwrap();
        assert!(install_local_skill(&d, &src, &targets).is_err());
        assert!(!d.legacy_codex.join("demo").exists());
        for root in [&d.codex, &d.agy] {
            assert!(is_symlink_to(&root.join("demo"), &d.ssot.join("demo")));
        }
        detach_skill(&d, "demo", ToolKind::Codex).unwrap();
        fs::write(d.ssot.join("demo/SKILL.md"), "changed").unwrap();
        assert_eq!(
            read_skill_markdown(&d, "demo", Some(ToolKind::Antigravity)).unwrap(),
            "changed"
        );
        assert!(read_skill_markdown(&d, "demo", Some(ToolKind::Codex))
            .unwrap()
            .contains("original"));
        toggle_skill_for_tool(&d, "demo", ToolKind::Antigravity, false).unwrap();
        assert!(d.ssot.join("demo/SKILL.md").is_file());
        toggle_skill_for_tool(&d, "demo", ToolKind::Antigravity, true).unwrap();
        assert_eq!(
            read_skill_markdown(&d, "demo", Some(ToolKind::Antigravity)).unwrap(),
            "changed"
        );
        assert!(src.join("SKILL.md").is_file());
    }

    #[test]
    fn staging_failure_preserves_previous_version() {
        let tmp = tempdir().unwrap();
        let dest = tmp.path().join("original");
        fs::write(&dest, "old").unwrap();
        assert!(publish(&dest, |_| Ok(())).is_err());
        assert_eq!(fs::read_to_string(dest).unwrap(), "old");
    }

    #[test]
    fn scans_detects_conflicts_imports_and_toggles_with_backups() {
        let tmp = tempdir().unwrap();
        let dirs = fixture(tmp.path());

        // .system should be ignored; same skill across both; conflicting skill across both
        write_skill(&dirs.codex, ".system", "ignored");
        write_skill(&dirs.codex, "shared-skill", "same body");
        write_skill(&dirs.agy, "shared-skill", "same body");
        write_skill(&dirs.codex, "conflict-skill", "codex version");
        write_skill(&dirs.agy, "conflict-skill", "agy version");
        write_skill(&dirs.codex, "codex-only", "only codex");
        // Plugin skill
        write_skill(
            &dirs.agy_plugins.join("my-plugin/skills"),
            "plug-a",
            "plugin",
        );

        let inv = scan_skills(&dirs).unwrap();
        assert_eq!(inv.plugin_skills.len(), 1);
        assert_eq!(inv.plugin_skills[0].plugin_name, "my-plugin");

        let ids: Vec<&str> = inv.user_skills.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["codex-only", "conflict-skill", "shared-skill"]);
        assert!(inv.user_skills[1].has_conflict);
        assert!(!inv.user_skills[2].has_conflict);
        assert_eq!(inv.user_skills[2].description, "desc for shared-skill");

        // Import all skips conflicts, links shared & codex-only, creates backups
        let report = import_all_skills_to_ssot(&dirs).unwrap();
        assert_eq!(report.conflicts, vec!["conflict-skill"]);
        assert!(report.imported.contains(&"shared-skill".to_string()));
        assert!(!crate::backup::list_backups_in(&dirs.backups).is_empty());

        // Toggle codex-only ON for Antigravity -> symlink created
        toggle_skill_for_tool(&dirs, "codex-only", ToolKind::Antigravity, true).unwrap();
        let inv2 = scan_skills(&dirs).unwrap();
        let codex_only = inv2
            .user_skills
            .iter()
            .find(|s| s.id == "codex-only")
            .unwrap();
        assert_eq!(codex_only.codex_status, SkillSyncStatus::LinkedToSsot);
        assert_eq!(codex_only.agy_status, SkillSyncStatus::LinkedToSsot);

        // Resolve conflict preferring Codex
        import_skill_to_ssot(&dirs, "conflict-skill", ToolKind::Codex).unwrap();
        let inv3 = scan_skills(&dirs).unwrap();
        let conflict = inv3
            .user_skills
            .iter()
            .find(|s| s.id == "conflict-skill")
            .unwrap();
        assert_eq!(conflict.codex_status, SkillSyncStatus::LinkedToSsot);
        assert_eq!(conflict.agy_status, SkillSyncStatus::LocalCopyDiffers);
        assert!(conflict.has_conflict);

        // A stale UI request must never delete a local copy.
        assert!(
            toggle_skill_for_tool(&dirs, "conflict-skill", ToolKind::Antigravity, false).is_err()
        );
        assert!(
            read_skill_markdown(&dirs, "conflict-skill", Some(ToolKind::Antigravity))
                .unwrap()
                .contains("agy version")
        );
    }
    #[test]
    fn discovery_baseline_restart_dismiss_and_reinstall() {
        let tmp = tempdir().unwrap();
        let dirs = fixture(tmp.path());
        let state = tmp.path().join("journal.json");
        write_skill(&dirs.legacy_codex, "old", "keep");
        write_skill(&dirs.codex, ".system", "ignore");
        write_skill(&dirs.agy_plugins, "plugin", "ignore");
        fs::write(dirs.codex.join("README.md"), "not a skill").unwrap();
        let scan = |dismiss| discovery::update(&dirs, &state, None, dismiss, None).unwrap();
        assert!(scan(None).view.pending.is_empty());
        write_skill(&dirs.agy, "new", "hello");
        let first = scan(None);
        assert_eq!(first.found, vec!["new"]);
        assert_eq!(first.view.pending["new"].source, ToolKind::Antigravity);
        assert!(!first.view.auto_share);
        assert!(!scan(None).changed);
        assert!(scan(Some("new")).view.pending.is_empty());
        assert!(scan(None).view.pending.is_empty());
        assert!(!dirs.ssot.exists());
        fs::remove_dir_all(dirs.agy.join("new")).unwrap();
        scan(None);
        write_skill(&dirs.agy, "new", "again");
        assert_eq!(scan(None).found, vec!["new"]);
        let result = set_shared(&dirs, vec!["new".into()], true);
        assert!(result.failed.is_empty());
        assert!(scan(None).view.pending.is_empty());
        assert!(scan(None).found.is_empty());
    }

    #[test]
    fn auto_share_waits_for_stable_contents_and_preserves_explicit_choices() {
        let tmp = tempdir().unwrap();
        let dirs = fixture(tmp.path());
        let state = tmp.path().join("journal.json");
        let scan = |when, auto| discovery::poll(&dirs, &state, auto, None, None, when).unwrap();
        scan(0, None);
        write_skill(&dirs.codex, "prior", "keep");
        assert!(!scan(5, Some(true)).view.pending["prior"].checking);
        write_skill(&dirs.legacy_codex, "new", "first");
        assert!(scan(10, None).view.pending["new"].checking);
        fs::write(dirs.legacy_codex.join("new/data.txt"), "final").unwrap();
        assert!(scan(15, None).shared.is_empty());
        assert!(scan(19, None).shared.is_empty());
        assert_eq!(scan(20, None).shared, vec!["new"]);
        assert!(!dirs.codex.join("new").exists());
        assert!(!dirs.codex.join("prior").is_symlink());
        assert_eq!(
            fs::read_to_string(dirs.agy.join("new/data.txt")).unwrap(),
            "final"
        );
        assert!(scan(25, None).found.is_empty());
        toggle_skill_for_tool(&dirs, "new", ToolKind::Antigravity, false).unwrap();
        scan(30, None);
        assert!(!dirs.agy.join("new").exists());
        write_skill(&dirs.agy, "stop", "stop");
        scan(35, None);
        assert!(!scan(41, Some(false)).view.pending["stop"].checking);
        assert!(scan(55, Some(true)).shared.is_empty());
        assert!(!dirs.codex.join("stop").exists());
    }

    #[test]
    fn unsafe_or_conflicting_arrivals_stay_pending_and_never_overwrite() {
        let tmp = tempdir().unwrap();
        let dirs = fixture(tmp.path());
        let state = tmp.path().join("journal.json");
        let scan = |when| discovery::poll(&dirs, &state, Some(true), None, None, when).unwrap();
        scan(0);
        write_skill(&dirs.codex, "both", "first");
        write_skill(&dirs.agy, "both", "second");
        write_skill(&dirs.agy, "repo", "local");
        fs::create_dir_all(dirs.agy.join("repo/.git")).unwrap();
        let view = scan(10).view;
        assert!(view.pending["both"].error.is_some());
        assert!(view.pending["repo"].error.is_some());
        assert!(scan(20).shared.is_empty());
        assert!(!dirs.ssot.exists());
        assert!(fs::read_to_string(dirs.agy.join("both/SKILL.md"))
            .unwrap()
            .contains("second"));
    }

    #[test]
    fn batch_isolates_conflicts_and_keeps_shared_files_on_disable() {
        let tmp = tempdir().unwrap();
        let d = fixture(tmp.path());
        write_skill(&d.agy, "ok", "source");
        write_skill(&d.codex, "bad", "A");
        write_skill(&d.agy, "bad", "B");
        let report = set_shared(
            &d,
            vec!["bad".into(), "ok".into(), "ok".into(), "../escape".into()],
            true,
        );
        assert_eq!(report.completed, vec!["ok"]);
        assert_eq!(report.failed.len(), 2);
        assert!(!d.ssot.join("bad").exists());
        assert!(!d.codex.join("bad").is_symlink());
        assert!(!crate::backup::list_backups_in(&d.backups).is_empty());
        for root in [&d.agy, &d.codex] {
            assert!(is_symlink_to(&root.join("ok"), &d.ssot.join("ok")));
        }
        assert!(set_shared(&d, vec!["ok".into()], false).failed.is_empty());
        assert!(d.ssot.join("ok/SKILL.md").is_file());
        assert!(!d.codex.join("ok").is_symlink() && !d.agy.join("ok").is_symlink());
        assert!(set_shared(&d, vec!["ok".into()], true).failed.is_empty());
    }

    #[test]
    fn second_link_failure_rolls_back_local_folder_and_external_import() {
        let tmp = tempdir().unwrap();
        let mut dirs = fixture(tmp.path());
        // Alias the two destinations to force a collision only after the first link exists.
        dirs.agy = dirs.codex.clone();
        write_skill(&dirs.codex, "local", "preserve");
        let report = set_shared(&dirs, vec!["local".into()], true);
        assert_eq!(report.failed.len(), 1);
        assert!(!dirs.codex.join("local").is_symlink());
        assert!(fs::read_to_string(dirs.codex.join("local/SKILL.md"))
            .unwrap()
            .contains("preserve"));
        assert!(!dirs.ssot.join("local").exists());
        write_skill(tmp.path(), "external", "preserve");
        assert!(install_local_skill(&dirs, &tmp.path().join("external"), &share::BOTH).is_err());
        assert!(!dirs.codex.join("external").is_symlink());
        assert!(!dirs.ssot.join("external").exists());
        assert!(tmp.path().join("external/SKILL.md").is_file());
    }
}
