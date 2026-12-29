//! Cheap directory polling. Only hash a newly installed folder when automatic
//! sharing is requested. Persist the baseline and decisions across app restarts.
use super::*;
use anyhow::Context;

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Discovery {
    pub auto_share: bool,
    #[serde(default)]
    pub muted: bool,
    pub pending: BTreeMap<String, DiscoveryItem>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryItem {
    pub source: ToolKind,
    pub error: Option<String>,
    pub checking: bool,
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct Journal {
    view: Discovery,
    known: BTreeMap<String, u8>,
    candidates: BTreeMap<String, (String, i64)>,
}

pub struct DiscoveryUpdate {
    pub view: Discovery,
    pub changed: bool,
    pub found: Vec<String>,
    pub shared: Vec<String>,
}

fn read(path: &Path) -> anyhow::Result<Option<Journal>> {
    match fs::read(path) {
        Ok(raw) => Ok(Some(
            serde_json::from_slice(&raw).context("技能发现记录无法读取，已暂停自动共享")?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn save(path: &Path, journal: &Journal) -> anyhow::Result<()> {
    let root = path.parent().context("缺少配置目录")?;
    fs::create_dir_all(root)?;
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(tmp.as_file_mut(), journal)?;
    tmp.persist(path)?;
    Ok(())
}

fn observe(dirs: &SkillsDirs) -> anyhow::Result<BTreeMap<String, u8>> {
    let mut current = BTreeMap::new();
    for (bit, root) in [(1, &dirs.codex), (2, &dirs.legacy_codex), (4, &dirs.agy)] {
        let entries = match fs::read_dir(root) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            other => other?,
        };
        for entry in entries {
            let entry = entry?;
            let Ok(id) = entry.file_name().into_string() else {
                continue;
            };
            if validate_skill_id(&id).is_err() {
                continue;
            }
            let folder = entry.path();
            if !folder.is_dir() {
                continue;
            }
            match fs::metadata(folder.join("SKILL.md")) {
                Ok(meta) if meta.is_file() => (),
                Ok(_) => continue,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            }
            // Keep managed links in the baseline, but never offer them for sharing.
            *current.entry(id).or_default() |= bit;
        }
    }
    Ok(current)
}

fn standalone(dirs: &SkillsDirs, id: &str, source: ToolKind) -> PathBuf {
    match source {
        ToolKind::Codex => dirs.codex_path(id),
        ToolKind::Antigravity => dirs.agy.join(id),
    }
}

fn candidate_hash(
    dirs: &SkillsDirs,
    id: &str,
    item: &DiscoveryItem,
    bits: u8,
) -> anyhow::Result<String> {
    dirs.check_id(id)?;
    anyhow::ensure!(
        bits.count_ones() == 1 && !dirs.ssot.join(id).try_exists()?,
        "已有同名技能，请核对版本"
    );
    let path = standalone(dirs, id, item.source);
    anyhow::ensure!(!path.is_symlink(), "外部链接需手动核对");
    let hash = hash_dir(&path)?;
    anyhow::ensure!(
        !fs::read_to_string(path.join("SKILL.md"))?.trim().is_empty(),
        "SKILL.md 内容为空"
    );
    Ok(hash)
}

pub fn update(
    dirs: &SkillsDirs,
    path: &Path,
    auto_share: Option<bool>,
    dismiss: Option<&str>,
    muted: Option<bool>,
) -> anyhow::Result<DiscoveryUpdate> {
    poll(
        dirs,
        path,
        auto_share,
        dismiss,
        muted,
        chrono::Utc::now().timestamp(),
    )
}

pub(super) fn poll(
    dirs: &SkillsDirs,
    path: &Path,
    auto_share: Option<bool>,
    dismiss: Option<&str>,
    muted: Option<bool>,
    now: i64,
) -> anyhow::Result<DiscoveryUpdate> {
    let previous = read(path)?;
    let mut state = previous.clone().unwrap_or_default();
    if let Some(muted) = muted {
        state.view.muted = muted;
    }
    let mut current = observe(dirs)?;
    let mut found = vec![];
    let mut shared = vec![];
    if let Some(id) = dismiss {
        state.view.pending.remove(id);
    }
    state.view.pending.retain(|id, item| {
        current.contains_key(id)
            && validate_skill_id(id).is_ok()
            && standalone(dirs, id, item.source).join("SKILL.md").is_file()
            && !is_symlink_to(&standalone(dirs, id, item.source), &dirs.ssot.join(id))
    });
    if previous.is_some() {
        for (id, &bits) in &current {
            let added = bits & !state.known.get(id).copied().unwrap_or_default();
            if added == 0 || Some(id.as_str()) == dismiss {
                continue;
            }
            let source = if added & 3 != 0 {
                ToolKind::Codex
            } else {
                ToolKind::Antigravity
            };
            if is_symlink_to(&standalone(dirs, id, source), &dirs.ssot.join(id)) {
                continue;
            }
            let checking = state.view.auto_share && auto_share != Some(false);
            if !checking {
                found.push(id.clone());
            }
            state.view.pending.insert(
                id.clone(),
                DiscoveryItem {
                    source,
                    checking,
                    error: None,
                },
            );
        }
    }
    if let Some(on) = auto_share {
        state.view.auto_share = on;
    }
    for (id, item) in state.view.pending.iter_mut() {
        if !state.view.auto_share {
            item.checking = false;
        }
        if !item.checking {
            continue;
        }
        let attempt = (|| -> anyhow::Result<()> {
            let hash = candidate_hash(dirs, id, item, current[id])?;
            if let Some((last, since)) = state.candidates.get(id) {
                if last == &hash {
                    if now.saturating_sub(*since) < 5 {
                        return Ok(());
                    }
                    share::apply(dirs, id, &share::BOTH, true, None, Some(&hash))?;
                    shared.push(id.clone());
                    return Ok(());
                }
            }
            state.candidates.insert(id.clone(), (hash, now));
            Ok(())
        })();
        if let Err(e) = attempt {
            item.error = Some(format!("{e:#}"));
            item.checking = false;
            found.push(id.clone());
        }
    }
    for id in &shared {
        state.view.pending.remove(id);
        // Only update this id. Other external arrivals belong to the next poll.
        let codex_bit = if dirs.legacy_codex.join(id).is_symlink() {
            2
        } else {
            1
        };
        current.insert(id.clone(), codex_bit | 4);
    }
    state
        .candidates
        .retain(|id, _| state.view.pending.get(id).is_some_and(|item| item.checking));
    state.known = current;
    let changed = previous.as_ref() != Some(&state);
    if changed {
        save(path, &state)?;
    }
    Ok(DiscoveryUpdate {
        view: state.view,
        changed,
        found,
        shared,
    })
}
