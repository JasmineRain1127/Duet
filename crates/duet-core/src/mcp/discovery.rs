use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::models::ToolKind;

use super::{scan_configured_mcp_servers, set_mcp_shared, McpPaths, McpSyncStatus};

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDiscovery {
    pub auto_share: bool,
    #[serde(default)]
    pub muted: bool,
    pub pending: BTreeMap<String, McpDiscoveryItem>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDiscoveryItem {
    pub source: ToolKind,
    pub error: Option<String>,
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct Journal {
    view: McpDiscovery,
    known: BTreeMap<String, u8>,
}

pub struct McpDiscoveryUpdate {
    pub view: McpDiscovery,
    pub changed: bool,
    pub found: Vec<String>,
    pub shared: Vec<String>,
}

const BIT_CODEX: u8 = 1;
const BIT_AGY: u8 = 2;

fn read(path: &Path) -> anyhow::Result<Option<Journal>> {
    match fs::read(path) {
        Ok(raw) => Ok(Some(
            serde_json::from_slice(&raw).context("MCP 发现记录无法读取，已暂停自动共享")?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn save(path: &Path, journal: &Journal) -> anyhow::Result<()> {
    let root = path.parent().context("缺少配置目录")?;
    fs::create_dir_all(root)?;
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer_pretty(tmp.as_file_mut(), journal)?;
    tmp.persist(path)?;
    Ok(())
}

pub fn update(
    paths: &McpPaths,
    journal_path: &Path,
    auto_share: Option<bool>,
    dismiss: Option<&str>,
    muted: Option<bool>,
) -> anyhow::Result<McpDiscoveryUpdate> {
    let previous = read(journal_path)?;
    let mut state = previous.clone().unwrap_or_default();
    if let Some(muted) = muted {
        state.view.muted = muted;
    }

    let (user_servers, _) = scan_configured_mcp_servers(paths)?;
    let mut current: BTreeMap<String, u8> = BTreeMap::new();
    let mut entry_map = BTreeMap::new();
    for entry in &user_servers {
        let mut bits = 0u8;
        if entry.codex_configured {
            bits |= BIT_CODEX;
        }
        if entry.agy_configured {
            bits |= BIT_AGY;
        }
        if bits != 0 {
            current.insert(entry.id.clone(), bits);
        }
        entry_map.insert(entry.id.clone(), entry);
    }

    let mut found = Vec::new();
    let mut shared = Vec::new();

    if let Some(id) = dismiss {
        state.view.pending.remove(id);
    }

    state.view.pending.retain(|id, _| {
        let Some(entry) = entry_map.get(id) else {
            return false;
        };
        let both_synced = entry.in_ssot
            && entry.codex_status == McpSyncStatus::SyncedToSsot
            && entry.agy_status == McpSyncStatus::SyncedToSsot
            && !entry.has_conflict;
        !both_synced
    });

    if previous.is_some() {
        for (id, &bits) in &current {
            let prev_bits = state.known.get(id).copied().unwrap_or_default();
            let added = bits & !prev_bits;
            if added == 0 || Some(id.as_str()) == dismiss {
                continue;
            }
            let Some(entry) = entry_map.get(id) else {
                continue;
            };
            let both_synced = entry.in_ssot
                && entry.codex_status == McpSyncStatus::SyncedToSsot
                && entry.agy_status == McpSyncStatus::SyncedToSsot
                && !entry.has_conflict;
            if both_synced {
                continue;
            }
            let source = if (added & BIT_CODEX) != 0 {
                ToolKind::Codex
            } else {
                ToolKind::Antigravity
            };
            state.view.pending.insert(
                id.clone(),
                McpDiscoveryItem {
                    source,
                    error: if entry.has_conflict {
                        Some("两端配置不同，请先核对".to_string())
                    } else {
                        None
                    },
                },
            );
            if !(state.view.auto_share && auto_share != Some(false)) {
                found.push(id.clone());
            }
        }
    }

    if let Some(on) = auto_share {
        state.view.auto_share = on;
    }

    if state.view.auto_share {
        let candidate_ids: Vec<String> = state.view.pending.keys().cloned().collect();
        for id in candidate_ids {
            let should_attempt = entry_map.get(&id).is_some_and(|e| {
                !e.has_conflict
                    && ((e.codex_configured && !e.agy_configured)
                        || (e.agy_configured && !e.codex_configured))
            });
            if !should_attempt {
                continue;
            }
            let report = set_mcp_shared(paths, vec![id.clone()], true);
            if let Some(err) = report.failed.get(&id) {
                if let Some(item) = state.view.pending.get_mut(&id) {
                    item.error = Some(err.clone());
                }
                if !found.contains(&id) {
                    found.push(id);
                }
            } else if report.completed.contains(&id) {
                shared.push(id.clone());
                state.view.pending.remove(&id);
                current.insert(id, BIT_CODEX | BIT_AGY);
            }
        }
    }

    state.known = current;
    let changed = previous.as_ref() != Some(&state);
    if changed {
        save(journal_path, &state)?;
    }

    Ok(McpDiscoveryUpdate {
        view: state.view,
        changed,
        found,
        shared,
    })
}
