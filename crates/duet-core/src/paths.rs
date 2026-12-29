use std::env;
use std::path::{Path, PathBuf};

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn duet_dir() -> PathBuf {
    home_dir().join(".duet")
}

pub fn duet_db_path() -> PathBuf {
    duet_dir().join("duet.db")
}

pub fn settings_path() -> PathBuf {
    duet_dir().join("settings.json")
}

pub fn duet_skills_dir() -> PathBuf {
    duet_dir().join("skills")
}

pub fn duet_mcp_dir() -> PathBuf {
    duet_dir().join("mcp")
}

pub fn duet_mcp_registry_path() -> PathBuf {
    duet_mcp_dir().join("registry.json")
}

pub fn duet_mcp_servers_dir() -> PathBuf {
    duet_mcp_dir().join("servers")
}

pub fn duet_mcp_discovery_path() -> PathBuf {
    duet_dir().join("mcp-discovery.json")
}

pub fn duet_backups_dir() -> PathBuf {
    duet_dir().join("backups")
}

pub fn codex_root_dir() -> PathBuf {
    if let Some(codex_home) = env::var_os("CODEX_HOME") {
        let p = PathBuf::from(codex_home);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    home_dir().join(".codex")
}

pub fn gemini_root_dir() -> PathBuf {
    home_dir().join(".gemini")
}

pub fn codex_skills_dir() -> PathBuf {
    codex_root_dir().join("skills")
}

pub fn agy_skills_dir() -> PathBuf {
    gemini_root_dir().join("config").join("skills")
}

pub fn codex_plugins_dir() -> PathBuf {
    codex_root_dir().join("plugins")
}

pub fn agy_plugins_dir() -> PathBuf {
    gemini_root_dir().join("config").join("plugins")
}

pub fn codex_config_toml_path() -> PathBuf {
    codex_root_dir().join("config.toml")
}

pub fn agy_mcp_config_path() -> PathBuf {
    gemini_root_dir().join("config").join("mcp_config.json")
}

pub fn codex_agents_md_path() -> PathBuf {
    codex_root_dir().join("AGENTS.md")
}

pub fn agy_rules_dir() -> PathBuf {
    gemini_root_dir().join("config").join("rules")
}

pub fn agy_bridge_sock_path() -> PathBuf {
    if let Some(explicit) = env::var_os("AGY_BRIDGE_SOCK") {
        let p = PathBuf::from(explicit);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    gemini_root_dir()
        .join("antigravity")
        .join("sidecar_data")
        .join("agy-bridge")
        .join("bridge.sock")
}

/// Resolves a CLI binary across PATH and common macOS/Linux install locations.
pub fn find_executable(name: &str, extra_candidates: &[&str]) -> Option<PathBuf> {
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
            #[cfg(windows)]
            {
                let exe = dir.join(format!("{name}.exe"));
                if is_executable_file(&exe) {
                    return Some(exe);
                }
            }
        }
    }

    for candidate in extra_candidates {
        let p = Path::new(candidate);
        if is_executable_file(p) {
            return Some(p.to_path_buf());
        }
    }

    None
}

pub fn find_codex_executable() -> Option<PathBuf> {
    find_executable(
        "codex",
        &[
            "/opt/homebrew/bin/codex",
            "/usr/local/bin/codex",
            "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex",
        ],
    )
}

pub fn find_agy_executable() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("ANTIGRAVITY_CLI_PATH") {
        let p = PathBuf::from(explicit);
        return is_executable_file(&p).then_some(p);
    }
    find_executable(
        "agy",
        &[
            "/opt/homebrew/bin/agy",
            "/usr/local/bin/agy",
            "/Applications/Antigravity.app/Contents/Resources/bin/agy",
        ],
    )
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}
