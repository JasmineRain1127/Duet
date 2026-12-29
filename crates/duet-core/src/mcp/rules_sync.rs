use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::backup::backup_path_into;

use super::{write_atomic, McpPaths};

pub const MCP_RULE_START: &str = "<!-- duet:mcp-ssot-start -->";
pub const MCP_RULE_END: &str = "<!-- duet:mcp-ssot-end -->";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpAgentRulesStatus {
    pub codex_configured: bool,
    pub agy_configured: bool,
    pub codex_path: String,
    pub agy_path: String,
}

pub fn codex_rule_block() -> String {
    format!(
        "{MCP_RULE_START}
## Unified MCP Storage & Discovery Policy (Managed by Duet)

- **Single unified location for personal/shared MCPs**: `~/.duet/mcp/` (`~/.duet/mcp/registry.json` is the canonical config SSOT; `~/.duet/mcp/servers/<mcp-id>/` stores the single on-disk copy of local MCP server scripts/repos).
- **Where to look first**: Whenever the user asks you to find, inspect, edit, or debug an MCP tool or its local server script, check `~/.duet/mcp/registry.json` and `~/.duet/mcp/servers/<mcp-id>/` **first**, rather than only searching `~/.codex/` or `~/.gemini/config/`.
- **Exceptions**: Host-builtin and single-side bridge MCPs (`node_repl`, `computer-use`, `agy-bridge`, `codex-agy-bridge`) and plugin-bundled MCPs remain in their respective host/plugin locations.
- **How to install or modify a personal MCP**: Keep at most one local directory under `~/.duet/mcp/servers/<mcp-id>/` (never create duplicate copies across `~/.codex/` and `~/.gemini/config/`), update `~/.duet/mcp/registry.json`, and project the entry into both `~/.codex/config.toml` (`[mcp_servers.<id>]`) and `~/.gemini/config/mcp_config.json` (`mcpServers.<id>`, skipping SSE-only servers for Antigravity).
{MCP_RULE_END}"
    )
}

pub fn agy_rule_block() -> String {
    format!(
        "{MCP_RULE_START}
## 统一 MCP 存放与查找规范（由 Duet 维护）

- **个人/共享 MCP 统一目录**：`~/.duet/mcp/`（其中 `~/.duet/mcp/registry.json` 为双端配置的单一真实来源 SSOT；本地脚本/自托管 MCP 代码统一只存一份在 `~/.duet/mcp/servers/<mcp-id>/`）。
- **查找 MCP 时优先查统一目录**：每当用户让你查找、检查、修改或排查某个个人 MCP 服务器或其本地代码时，**不要只去 `~/.gemini/config/` 或 `~/.codex/` 各自目录里找**，应优先检查 `~/.duet/mcp/registry.json` 与 `~/.duet/mcp/servers/<mcp-id>/`。
- **例外项**：宿主内置与单向桥接 MCP（`node_repl`、`computer-use`、`agy-bridge`、`codex-agy-bridge`）及各插件自带 MCP 仍保留在各自宿主或插件目录中，不迁入统一用户库。
- **新增/更新个人 MCP 约束**：本地源码只放 `~/.duet/mcp/servers/<mcp-id>/` 一处（严禁双端各存一份），配置写入 `~/.duet/mcp/registry.json` 并同步到 `~/.gemini/config/mcp_config.json` 与 `~/.codex/config.toml`（仅 SSE 传输的 MCP 跳过 Antigravity）。
{MCP_RULE_END}"
    )
}

pub fn check_mcp_agent_rules(paths: &McpPaths) -> McpAgentRulesStatus {
    McpAgentRulesStatus {
        codex_configured: file_has_rule_block(&paths.codex_agents_md),
        agy_configured: file_has_rule_block(&paths.agy_rules_md),
        codex_path: paths.codex_agents_md.to_string_lossy().to_string(),
        agy_path: paths.agy_rules_md.to_string_lossy().to_string(),
    }
}

pub fn sync_mcp_agent_rules(paths: &McpPaths) -> anyhow::Result<McpAgentRulesStatus> {
    upsert_rule_file(
        &paths.codex_agents_md,
        &paths.backups,
        "mcp-rule-codex",
        &codex_rule_block(),
    )?;
    upsert_rule_file(
        &paths.agy_rules_md,
        &paths.backups,
        "mcp-rule-agy",
        &agy_rule_block(),
    )?;
    Ok(check_mcp_agent_rules(paths))
}

fn file_has_rule_block(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    has_rule_markers(&text)
}

fn has_rule_markers(text: &str) -> bool {
    match (text.find(MCP_RULE_START), text.find(MCP_RULE_END)) {
        (Some(start), Some(end)) => start < end,
        _ => false,
    }
}

fn upsert_rule_file(
    target: &Path,
    backups_dir: &Path,
    backup_tag: &str,
    block: &str,
) -> anyhow::Result<()> {
    backup_path_into(backups_dir, target, backup_tag)?;
    let existing = match fs::read_to_string(target) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let updated = upsert_marked_block(&existing, block);
    if updated != existing || !target.exists() {
        write_atomic(target, &updated)?;
    }
    Ok(())
}

fn upsert_marked_block(existing: &str, block: &str) -> String {
    if let (Some(start), Some(end)) = (existing.find(MCP_RULE_START), existing.find(MCP_RULE_END)) {
        if start < end {
            let after_end = end + MCP_RULE_END.len();
            let mut out = String::with_capacity(existing.len() + block.len());
            out.push_str(&existing[..start]);
            out.push_str(block);
            out.push_str(&existing[after_end..]);
            return out;
        }
    }
    let trimmed = existing.trim_end();
    if trimmed.is_empty() {
        format!("{block}\n")
    } else {
        format!("{trimmed}\n\n{block}\n")
    }
}
