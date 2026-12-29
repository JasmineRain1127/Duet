//! Each skill is its own transaction. Stage original directories beside their
//! destinations, retaining them until every requested link is verified.
use super::*;
use anyhow::{ensure, Context};

pub(super) const BOTH: [ToolKind; 2] = [ToolKind::Codex, ToolKind::Antigravity];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareReport {
    pub completed: Vec<String>,
    pub failed: BTreeMap<String, String>,
}

pub fn set_shared(dirs: &SkillsDirs, ids: Vec<String>, enabled: bool) -> ShareReport {
    let mut report = ShareReport {
        completed: vec![],
        failed: BTreeMap::new(),
    };
    for id in ids.into_iter().collect::<BTreeSet<_>>() {
        match apply(dirs, &id, &BOTH, enabled, None, None) {
            Ok(()) => report.completed.push(id),
            Err(e) => {
                report.failed.insert(id, format!("{e:#}"));
            }
        }
    }
    report
}

fn exists(path: &Path) -> anyhow::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

struct Change {
    path: PathBuf,
    previous: Option<tempfile::TempDir>,
    installed: bool,
}

impl Change {
    fn stage(path: PathBuf, replace: bool) -> anyhow::Result<Self> {
        let parent = path.parent().context("缺少技能目录")?;
        fs::create_dir_all(parent)?;
        let previous = if replace {
            let tmp = tempfile::Builder::new()
                .prefix(".duet-")
                .tempdir_in(parent)?;
            fs::rename(&path, tmp.path().join("old"))?;
            Some(tmp)
        } else {
            None
        };
        Ok(Self {
            path,
            previous,
            installed: false,
        })
    }

    fn rollback(self, shared: &Path) -> anyhow::Result<()> {
        // Keep the original on disk even if a concurrent external edit blocks recovery.
        let old = self.previous.map(|dir| dir.keep());
        let restore = || -> anyhow::Result<()> {
            if self.installed {
                ensure!(is_symlink_to(&self.path, shared), "链接已被外部修改");
                remove_path(&self.path)?;
            }
            if let Some(dir) = &old {
                ensure!(!exists(&self.path)?, "目标路径已被占用");
                fs::rename(dir.join("old"), &self.path)?;
                let _ = fs::remove_dir(dir);
            }
            Ok(())
        };
        restore().with_context(|| {
            format!(
                "还原失败，请核对 {}",
                old.as_ref().unwrap_or(&self.path).display()
            )
        })
    }
}

pub(super) fn apply(
    dirs: &SkillsDirs,
    id: &str,
    targets: &[ToolKind],
    enabled: bool,
    external: Option<&Path>,
    stable_hash: Option<&str>,
) -> anyhow::Result<()> {
    dirs.check_id(id)?;
    ensure!(!targets.is_empty(), "请选择安装位置");
    let shared = dirs.ssot.join(id);
    let paths = [dirs.codex_path(id), dirs.agy.join(id)];
    let mut plan = Vec::new();
    let mut source = external.map(Path::to_path_buf);
    if exists(&shared)? {
        ensure!(stable_hash.is_none(), "发现同名共享版本，请核对");
        ensure!(
            external.is_none() && !shared.is_symlink() && shared.join("SKILL.md").is_file(),
            "共享库已有同名项目或外部链接"
        );
        source = Some(shared.clone());
    }
    // A single-client install may need to adopt a local copy on the other side.
    let adopt = enabled
        && source.is_none()
        && !BOTH
            .iter()
            .zip(&paths)
            .any(|(tool, path)| targets.contains(tool) && path.join("SKILL.md").is_file());
    for (tool, path) in BOTH.into_iter().zip(paths) {
        let requested = targets.contains(&tool);
        if !requested && !adopt {
            continue;
        }
        let present = exists(&path)?;
        if !present {
            if requested && enabled {
                plan.push((tool, path, false));
            }
            continue;
        }
        if is_symlink_to(&path, &shared) {
            if !enabled {
                plan.push((tool, path, true));
            }
            continue;
        }
        ensure!(enabled, "只允许移出共享引用，本地文件已保留");
        ensure!(
            !path.is_symlink() && path.join("SKILL.md").is_file(),
            "同名项目或外部链接已保留"
        );
        source.get_or_insert_with(|| path.clone());
        plan.push((tool, path, true));
    }
    if plan.is_empty() {
        return Ok(());
    }
    let src = source.context("找不到有效的技能来源")?;
    let expected = if enabled {
        hash_dir(&src)?
    } else {
        String::new()
    };
    if let Some(stable) = stable_hash {
        ensure!(
            stable == expected && plan.iter().filter(|(_, _, present)| *present).count() == 1,
            "安装内容已变化，请核对后共享"
        );
    }
    for (_, path, present) in &plan {
        if enabled && *present {
            ensure!(
                hash_dir(path)? == expected,
                "两端或共享版本不同，原文件已保留"
            );
        }
    }
    for (tool, path, present) in &plan {
        if enabled && *present {
            backup_path_into(
                &dirs.backups,
                path,
                &format!("skill-{}-{id}", tool.as_str()),
            )?;
        }
    }

    let created = enabled && src != shared;
    if created {
        ensure!(!exists(&shared)?, "共享库已发生变化");
        publish_copy(&src, &shared)?;
    }
    let mut changes = Vec::new();
    let result = (|| -> anyhow::Result<()> {
        for (tool, path, present) in plan {
            let change = Change::stage(path, present)
                .with_context(|| format!("无法准备 {} 目录", tool.display_name()))?;
            changes.push(change);
            let current = changes.last_mut().unwrap();
            if let Some(tmp) = &current.previous {
                let old = tmp.path().join("old");
                if enabled {
                    ensure!(
                        !old.is_symlink() && hash_dir(&old)? == expected,
                        "原文件已发生变化"
                    );
                } else {
                    // Relative symlinks are interpreted relative to their original parent.
                    let target = current.path.parent().unwrap().join(fs::read_link(&old)?);
                    ensure!(
                        target.canonicalize()? == shared.canonicalize()?,
                        "链接已发生变化"
                    );
                }
            }
            if enabled {
                #[cfg(unix)]
                std::os::unix::fs::symlink(&shared, &current.path)?;
                #[cfg(windows)]
                std::os::windows::fs::symlink_dir(&shared, &current.path)?;
                current.installed = true;
            }
        }
        if enabled {
            ensure!(hash_dir(&shared)? == expected, "共享版本校验失败");
            for change in &changes {
                ensure!(
                    is_symlink_to(&change.path, &shared) && change.path.join("SKILL.md").is_file(),
                    "链接校验失败"
                );
                if let Some(tmp) = &change.previous {
                    ensure!(
                        hash_dir(&tmp.path().join("old"))? == expected,
                        "安装期间原文件已发生变化"
                    );
                }
            }
        }
        Ok(())
    })();
    if let Err(err) = result {
        let mut failures = Vec::new();
        for change in changes.into_iter().rev() {
            if let Err(e) = change.rollback(&shared) {
                failures.push(format!("{e:#}"));
            }
        }
        if created && failures.is_empty() {
            if shared.is_symlink()
                || hash_dir(&shared).ok().as_ref() != Some(&expected)
                || fs::remove_dir_all(&shared).is_err()
            {
                failures.push(format!("共享目录已保留 {}", shared.display()));
            }
        }
        ensure!(failures.is_empty(), "{err:#}。{}", failures.join("，"));
        return Err(err);
    }
    Ok(())
}
