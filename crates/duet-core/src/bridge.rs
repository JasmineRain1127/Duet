use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::mcp::{delete_mcp_server, list_mcp_servers, upsert_mcp_server, McpPaths, McpServerSpec, McpTransport};
use crate::models::ToolKind;
use crate::paths::{agy_bridge_sock_path, agy_skills_dir, find_agy_executable, find_executable};

pub const CODEX_AGY_BRIDGE_ID: &str = "codex-agy-bridge";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeStatus {
    pub codex_agy_bridge_installed: bool,
    pub uvx_path: Option<String>,
    pub agy_path: Option<String>,
    pub tmux_installed: bool,
    pub agy_codex_bridge_skill_enabled: bool,
    pub agy_sidecar_socket_ready: bool,
}

pub fn get_bridge_status() -> anyhow::Result<BridgeStatus> {
    let agy_skill = agy_skills_dir().join("codex-bridge").join("SKILL.md");
    let sock = agy_bridge_sock_path();
    let mut status = get_bridge_status_with(&McpPaths::default(), &agy_skill)?;
    status.agy_sidecar_socket_ready = sock.exists();
    Ok(status)
}

pub fn get_bridge_status_with(
    mcp_paths: &McpPaths,
    agy_codex_bridge_skill_md: &Path,
) -> anyhow::Result<BridgeStatus> {
    let servers = list_mcp_servers(mcp_paths)?;
    let codex_agy_bridge_installed = servers
        .iter()
        .find(|s| s.id == CODEX_AGY_BRIDGE_ID)
        .is_some_and(|s| s.codex_configured && s.codex_enabled);

    let uvx_path = find_executable("uvx", &["/opt/homebrew/bin/uvx", "/usr/local/bin/uvx"])
        .map(|p| p.to_string_lossy().to_string());
    let agy_path = find_agy_executable().map(|p| p.to_string_lossy().to_string());
    let tmux_installed =
        find_executable("tmux", &["/opt/homebrew/bin/tmux", "/usr/local/bin/tmux"]).is_some();

    Ok(BridgeStatus {
        codex_agy_bridge_installed,
        uvx_path,
        agy_path,
        tmux_installed,
        agy_codex_bridge_skill_enabled: agy_codex_bridge_skill_md.is_file(),
        agy_sidecar_socket_ready: false,
    })
}

pub fn install_codex_agy_bridge() -> anyhow::Result<()> {
    let uvx = find_executable("uvx", &["/opt/homebrew/bin/uvx", "/usr/local/bin/uvx"])
        .ok_or_else(|| anyhow::anyhow!("未找到 uvx，请先通过 brew install uv 安装"))?;
    let agy = find_agy_executable()
        .ok_or_else(|| anyhow::anyhow!("未找到 agy CLI，请先安装 antigravity-cli"))?;
    install_codex_agy_bridge_with(
        &McpPaths::default(),
        &uvx.to_string_lossy(),
        &agy.to_string_lossy(),
    )
}

pub fn install_codex_agy_bridge_with(
    mcp_paths: &McpPaths,
    uvx_cmd: &str,
    agy_cmd: &str,
) -> anyhow::Result<()> {
    let mut env = BTreeMap::new();
    env.insert("AGY_CMD".to_string(), agy_cmd.to_string());

    let spec = McpServerSpec {
        transport: McpTransport::Stdio,
        command: Some(uvx_cmd.to_string()),
        args: vec!["codex-agy-bridge@latest".to_string()],
        cwd: None,
        url: None,
        headers: BTreeMap::new(),
        env,
    };
    upsert_mcp_server(mcp_paths, CODEX_AGY_BRIDGE_ID, &spec, true, false)
}

pub fn uninstall_codex_agy_bridge() -> anyhow::Result<()> {
    delete_mcp_server(&McpPaths::default(), CODEX_AGY_BRIDGE_ID, ToolKind::Codex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn installs_detects_and_uninstalls_codex_agy_bridge() {
        let tmp = tempdir().unwrap();
        let mcp_paths = McpPaths::for_test(tmp.path());
        let skill_md = tmp.path().join("gemini/config/skills/codex-bridge/SKILL.md");
        fs::create_dir_all(skill_md.parent().unwrap()).unwrap();
        fs::write(&skill_md, "---\nname: codex-bridge\n---\n").unwrap();

        let st0 = get_bridge_status_with(&mcp_paths, &skill_md).unwrap();
        assert!(!st0.codex_agy_bridge_installed);
        assert!(st0.agy_codex_bridge_skill_enabled);

        install_codex_agy_bridge_with(&mcp_paths, "/opt/homebrew/bin/uvx", "/opt/homebrew/bin/agy")
            .unwrap();
        let st1 = get_bridge_status_with(&mcp_paths, &skill_md).unwrap();
        assert!(st1.codex_agy_bridge_installed);

        let toml_text = fs::read_to_string(&mcp_paths.codex_config).unwrap();
        assert!(toml_text.contains("codex-agy-bridge@latest"));
        assert!(toml_text.contains("AGY_CMD"));

        delete_mcp_server(&mcp_paths, CODEX_AGY_BRIDGE_ID, ToolKind::Codex).unwrap();
        let st2 = get_bridge_status_with(&mcp_paths, &skill_md).unwrap();
        assert!(!st2.codex_agy_bridge_installed);
    }
}
