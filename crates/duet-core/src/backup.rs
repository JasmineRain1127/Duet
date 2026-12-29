use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};

pub const BACKUP_MAX_AGE_DAYS: i64 = 7;
pub const BACKUP_MAX_TOTAL_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupEntry {
    pub name: String,
    pub path: String,
    pub created_at: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupPruneReport {
    pub removed_count: usize,
    pub freed_bytes: u64,
    pub remaining_count: usize,
    pub remaining_bytes: u64,
}

/// Backs up `target` (file, directory, or symlink) under `backups_root/<timestamp>-<tag>/`
/// before any destructive modification. Returns `Ok(None)` if `target` does not exist.
pub fn backup_path_into(
    backups_root: &Path,
    target: &Path,
    tag: &str,
) -> anyhow::Result<Option<PathBuf>> {
    let Ok(meta) = fs::symlink_metadata(target) else {
        return Ok(None);
    };

    let stamp = Local::now().format("%Y%m%d-%H%M%S%.3f").to_string();
    let safe_tag: String = tag
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let dir_name = if safe_tag.is_empty() {
        stamp
    } else {
        format!("{stamp}-{safe_tag}")
    };

    let backup_dir = backups_root.join(&dir_name);
    fs::create_dir_all(&backup_dir)?;

    let leaf = target
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| std::ffi::OsString::from("item"));
    let dest = backup_dir.join(leaf);

    let saved_path = if meta.file_type().is_symlink() {
        let link_target = fs::read_link(target)?;
        let record_path = backup_dir.join("symlink-target.txt");
        fs::write(
            &record_path,
            format!("{} -> {}", target.display(), link_target.display()),
        )?;
        record_path
    } else if meta.is_dir() {
        copy_dir_recursive(target, &dest)?;
        dest
    } else {
        fs::copy(target, &dest)?;
        dest
    };

    let _ = prune_backups_in(
        backups_root,
        BACKUP_MAX_AGE_DAYS,
        BACKUP_MAX_TOTAL_BYTES,
        Some(&dir_name),
    );

    Ok(Some(saved_path))
}

pub fn backup_path(target: &Path, tag: &str) -> anyhow::Result<Option<PathBuf>> {
    backup_path_into(&crate::paths::duet_backups_dir(), target, tag)
}

pub fn copy_dir_recursive(src: &Path, dst: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_name = entry.file_name();
        if file_name == ".DS_Store" {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(&file_name);
        let ft = entry.file_type()?;
        if ft.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if ft.is_symlink() {
            let resolved = fs::read_link(&src_path)?;
            #[cfg(unix)]
            {
                let _ = std::os::unix::fs::symlink(&resolved, &dst_path);
            }
            #[cfg(not(unix))]
            {
                if src_path.is_dir() {
                    copy_dir_recursive(&src_path, &dst_path)?;
                } else {
                    let _ = fs::copy(&src_path, &dst_path);
                }
            }
        } else if ft.is_file() {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

pub fn list_backups_in(backups_root: &Path) -> Vec<BackupEntry> {
    let Ok(entries) = fs::read_dir(backups_root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let size_bytes = dir_size(&path);
        let created_at = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| {
                let dt: chrono::DateTime<Local> = t.into();
                dt.to_rfc3339()
            })
            .unwrap_or_default();
        out.push(BackupEntry {
            name,
            path: path.to_string_lossy().to_string(),
            created_at,
            size_bytes,
        });
    }
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

pub fn list_backups() -> Vec<BackupEntry> {
    list_backups_in(&crate::paths::duet_backups_dir())
}

fn parse_backup_timestamp(name: &str, path: &Path) -> chrono::DateTime<Local> {
    if let Some(dt) = name
        .get(..15)
        .and_then(|prefix| chrono::NaiveDateTime::parse_from_str(prefix, "%Y%m%d-%H%M%S").ok())
        .and_then(|naive| Local.from_local_datetime(&naive).earliest())
    {
        return dt;
    }

    path.metadata()
        .and_then(|m| m.modified())
        .map(chrono::DateTime::<Local>::from)
        .unwrap_or_else(|_| Local::now())
}

pub fn prune_backups_at(
    backups_root: &Path,
    now: chrono::DateTime<Local>,
    max_age_days: i64,
    max_total_bytes: u64,
    protect_name: Option<&str>,
) -> BackupPruneReport {
    let Ok(entries) = fs::read_dir(backups_root) else {
        return BackupPruneReport {
            removed_count: 0,
            freed_bytes: 0,
            remaining_count: 0,
            remaining_bytes: 0,
        };
    };

    let mut items: Vec<(String, PathBuf, chrono::DateTime<Local>, u64)> = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let ts = parse_backup_timestamp(&name, &path);
        let size = dir_size(&path);
        items.push((name, path, ts, size));
    }

    // Newest first
    items.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.0.cmp(&a.0)));

    let cutoff = now - chrono::Duration::days(max_age_days);
    let mut removed_count = 0usize;
    let mut freed_bytes = 0u64;
    let mut remaining_count = 0usize;
    let mut remaining_bytes = 0u64;

    for (name, path, ts, size) in items {
        let is_protected = protect_name == Some(name.as_str());
        let expired = ts < cutoff;
        let over_cap = remaining_bytes.saturating_add(size) > max_total_bytes;

        if !is_protected && (expired || over_cap) && fs::remove_dir_all(&path).is_ok() {
            removed_count += 1;
            freed_bytes = freed_bytes.saturating_add(size);
            continue;
        }

        remaining_count += 1;
        remaining_bytes = remaining_bytes.saturating_add(size);
    }

    BackupPruneReport {
        removed_count,
        freed_bytes,
        remaining_count,
        remaining_bytes,
    }
}

pub fn prune_backups_in(
    backups_root: &Path,
    max_age_days: i64,
    max_total_bytes: u64,
    protect_name: Option<&str>,
) -> BackupPruneReport {
    prune_backups_at(
        backups_root,
        Local::now(),
        max_age_days,
        max_total_bytes,
        protect_name,
    )
}

pub fn prune_backups() -> BackupPruneReport {
    prune_backups_in(
        &crate::paths::duet_backups_dir(),
        BACKUP_MAX_AGE_DAYS,
        BACKUP_MAX_TOTAL_BYTES,
        None,
    )
}

pub fn clear_backups_in(backups_root: &Path) -> anyhow::Result<BackupPruneReport> {
    if !backups_root.exists() {
        return Ok(BackupPruneReport {
            removed_count: 0,
            freed_bytes: 0,
            remaining_count: 0,
            remaining_bytes: 0,
        });
    }

    let mut removed_count = 0usize;
    let mut freed_bytes = 0u64;
    let mut remaining_count = 0usize;
    let mut remaining_bytes = 0u64;

    for entry in fs::read_dir(backups_root)? {
        let entry = entry?;
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let path = entry.path();
        let size = dir_size(&path);
        match fs::remove_dir_all(&path) {
            Ok(()) => {
                removed_count += 1;
                freed_bytes = freed_bytes.saturating_add(size);
            }
            Err(_) => {
                remaining_count += 1;
                remaining_bytes = remaining_bytes.saturating_add(size);
            }
        }
    }

    Ok(BackupPruneReport {
        removed_count,
        freed_bytes,
        remaining_count,
        remaining_bytes,
    })
}

pub fn clear_backups() -> anyhow::Result<BackupPruneReport> {
    clear_backups_in(&crate::paths::duet_backups_dir())
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_dir() {
                total = total.saturating_add(dir_size(&p));
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn backups_file_and_dir_without_overwriting() {
        let tmp = tempdir().unwrap();
        let backups = tmp.path().join("backups");
        let file = tmp.path().join("AGENTS.md");
        fs::write(&file, "# old rules").unwrap();

        let b1 = backup_path_into(&backups, &file, "codex-rules")
            .unwrap()
            .expect("backup created");
        assert!(b1.is_file());
        assert_eq!(fs::read_to_string(&b1).unwrap(), "# old rules");

        let missing = backup_path_into(&backups, &tmp.path().join("missing.txt"), "none").unwrap();
        assert!(missing.is_none());

        let list = list_backups_in(&backups);
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn prune_removes_backups_older_than_max_age() {
        let tmp = tempdir().unwrap();
        let backups = tmp.path().join("backups");
        fs::create_dir_all(&backups).unwrap();

        let now = Local::now();
        let recent_name = format!(
            "{}-recent",
            (now - chrono::Duration::days(2)).format("%Y%m%d-%H%M%S")
        );
        let old_name = format!(
            "{}-old",
            (now - chrono::Duration::days(10)).format("%Y%m%d-%H%M%S")
        );

        let recent_dir = backups.join(&recent_name);
        let old_dir = backups.join(&old_name);
        fs::create_dir_all(&recent_dir).unwrap();
        fs::create_dir_all(&old_dir).unwrap();
        fs::write(recent_dir.join("a.txt"), vec![b'a'; 128]).unwrap();
        fs::write(old_dir.join("b.txt"), vec![b'b'; 256]).unwrap();

        let report = prune_backups_at(&backups, now, 7, 100 * 1024 * 1024, None);
        assert_eq!(report.removed_count, 1);
        assert_eq!(report.freed_bytes, 256);
        assert_eq!(report.remaining_count, 1);
        assert_eq!(report.remaining_bytes, 128);
        assert!(recent_dir.exists());
        assert!(!old_dir.exists());
    }

    #[test]
    fn prune_enforces_size_cap_oldest_first_and_protects_newest() {
        let tmp = tempdir().unwrap();
        let backups = tmp.path().join("backups");
        fs::create_dir_all(&backups).unwrap();

        let now = Local::now();
        let n1 = format!(
            "{}-oldest",
            (now - chrono::Duration::hours(3)).format("%Y%m%d-%H%M%S")
        );
        let n2 = format!(
            "{}-middle",
            (now - chrono::Duration::hours(2)).format("%Y%m%d-%H%M%S")
        );
        let n3 = format!(
            "{}-newest",
            (now - chrono::Duration::hours(1)).format("%Y%m%d-%H%M%S")
        );

        for (name, len) in [(&n1, 400usize), (&n2, 400usize), (&n3, 600usize)] {
            let d = backups.join(name);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("data.bin"), vec![b'x'; len]).unwrap();
        }

        // Max total 500 bytes, protect n3 (600 bytes alone): n2 and n1 must both be pruned, n3 kept.
        let report = prune_backups_at(&backups, now, 7, 500, Some(&n3));
        assert_eq!(report.removed_count, 2);
        assert_eq!(report.freed_bytes, 800);
        assert_eq!(report.remaining_count, 1);
        assert_eq!(report.remaining_bytes, 600);
        assert!(backups.join(&n3).exists());
        assert!(!backups.join(&n2).exists());
        assert!(!backups.join(&n1).exists());
    }

    #[test]
    fn clear_backups_removes_all_entries() {
        let tmp = tempdir().unwrap();
        let backups = tmp.path().join("backups");
        fs::create_dir_all(&backups).unwrap();

        let d1 = backups.join("20261218-100000-one");
        let d2 = backups.join("20261218-110000-two");
        fs::create_dir_all(&d1).unwrap();
        fs::create_dir_all(&d2).unwrap();
        fs::write(d1.join("a.txt"), vec![1u8; 100]).unwrap();
        fs::write(d2.join("b.txt"), vec![2u8; 250]).unwrap();

        let report = clear_backups_in(&backups).unwrap();
        assert_eq!(report.removed_count, 2);
        assert_eq!(report.freed_bytes, 350);
        assert_eq!(report.remaining_count, 0);
        assert_eq!(report.remaining_bytes, 0);
        assert!(list_backups_in(&backups).is_empty());
    }
}
