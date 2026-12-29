use clap::{Parser, Subcommand};
use duet_core::mcp::{
    consolidate_local_mcp, import_all_mcp_to_ssot, list_mcp_servers, scan_mcp_inventory,
    sync_mcp_agent_rules, McpPaths,
};
use duet_core::rules::{load_rules, RulesPaths};
use duet_core::skills::{scan_skills, SkillsDirs};
use duet_core::snapshot::{collect_live_snapshot, SnapshotOptions};
use serde::Serialize;

#[derive(Parser)]
#[command(name = "duet-cli", version, about = "Duet CLI for Codex & Antigravity")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum McpAction {
    /// List unified MCP inventory (user, system, plugin, agent rules)
    List {
        /// Output JSON
        #[arg(long)]
        json: bool,
    },
    /// Inject/update unified MCP recognition block in AGENTS.md and GEMINI.md
    SyncAgentRules,
    /// Import all non-conflicting user MCPs into ~/.duet/mcp/registry.json
    ImportAll,
    /// Consolidate a local MCP folder into ~/.duet/mcp/servers/<id>
    Consolidate {
        /// MCP server ID
        id: String,
    },
}

#[derive(Subcommand)]
enum Commands {
    /// Fetch live quotas and usage statistics
    Snapshot {
        /// Output JSON
        #[arg(long)]
        json: bool,
        /// Skip calling `agy -p /usage`
        #[arg(long)]
        skip_agy_quota: bool,
    },
    /// Read-only inventory of Skills, MCP servers, and Rules
    ToolsSummary {
        /// Output JSON
        #[arg(long)]
        json: bool,
    },
    /// Manage unified MCP SSOT and dual-AI recognition rules
    Mcp {
        #[command(subcommand)]
        action: McpAction,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolsSummaryOutput {
    skills: duet_core::skills::SkillsInventory,
    mcp_servers: Vec<duet_core::mcp::McpServerEntry>,
    rules: duet_core::rules::RulesPair,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Snapshot {
            json,
            skip_agy_quota,
        } => {
            let snap = collect_live_snapshot(SnapshotOptions { skip_agy_quota }).await;
            if json {
                println!("{}", serde_json::to_string_pretty(&snap)?);
            } else {
                println!("=== Duet Snapshot ({}) ===", snap.refreshed_at);
                for q in &snap.quotas {
                    println!(
                        "[{} / {}] {}: {:.1}% remaining (used {:.1}%, src={})",
                        q.tool.display_name(),
                        q.group,
                        q.window,
                        q.remaining_percent,
                        q.used_percent,
                        q.source
                    );
                }
                println!(
                    "Codex tokens: today={} 7d={} 30d={}",
                    snap.codex_usage.today_tokens,
                    snap.codex_usage.seven_day_tokens,
                    snap.codex_usage.thirty_day_tokens
                );
                println!(
                    "Antigravity tokens: today={} 7d={} 30d={}",
                    snap.agy_usage.today_tokens,
                    snap.agy_usage.seven_day_tokens,
                    snap.agy_usage.thirty_day_tokens
                );
                println!(
                    "Combined tokens: today={} 7d={} 30d={}",
                    snap.combined_usage.today_tokens,
                    snap.combined_usage.seven_day_tokens,
                    snap.combined_usage.thirty_day_tokens
                );
                for w in &snap.warnings {
                    eprintln!("WARNING: {w}");
                }
            }
        }
        Commands::ToolsSummary { json } => {
            let skills = scan_skills(&SkillsDirs::default())?;
            let mcp_servers = list_mcp_servers(&McpPaths::default())?;
            let rules = load_rules(&RulesPaths::default(), None)?;
            if json {
                let out = ToolsSummaryOutput {
                    skills,
                    mcp_servers,
                    rules,
                };
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!(
                    "User skills: {}, Plugin skills: {}, MCP servers: {}, Agy rule files: {}",
                    skills.user_skills.len(),
                    skills.plugin_skills.len(),
                    mcp_servers.len(),
                    rules.agy_files.len()
                );
            }
        }
        Commands::Mcp { action } => match action {
            McpAction::List { json } => {
                let inv = scan_mcp_inventory(&McpPaths::default())?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&inv)?);
                } else {
                    println!("=== Duet MCP Inventory ===");
                    println!("SSOT Dir: {}", inv.ssot_dir);
                    println!("Registry: {}", inv.registry_path);
                    println!("Servers Dir: {}", inv.servers_dir);
                    println!(
                        "Agent Rules: Codex={} ({}) | Antigravity={} ({})",
                        inv.agent_rules.codex_configured,
                        inv.agent_rules.codex_path,
                        inv.agent_rules.agy_configured,
                        inv.agent_rules.agy_path
                    );
                    println!("\nUser MCPs ({}):", inv.user_servers.len());
                    for m in &inv.user_servers {
                        println!(
                            "  - {} [ssot={}, codex={:?}, agy={:?}, conflict={}, consolidatable={:?}]",
                            m.id,
                            m.in_ssot,
                            m.codex_status,
                            m.agy_status,
                            m.has_conflict,
                            m.consolidatable_local_dir
                        );
                    }
                    println!("\nSystem/Bridge MCPs ({}):", inv.system_servers.len());
                    for m in &inv.system_servers {
                        println!(
                            "  - {} [{:?}, codex_enabled={}, agy_configured={}]",
                            m.id, m.category, m.codex_enabled, m.agy_configured
                        );
                    }
                    println!("\nPlugin MCPs ({}):", inv.plugin_servers.len());
                    for p in &inv.plugin_servers {
                        println!(
                            "  - {}::{} ({}) -> {}",
                            p.tool.display_name(),
                            p.plugin_name,
                            p.id,
                            p.summary
                        );
                    }
                }
            }
            McpAction::SyncAgentRules => {
                let st = sync_mcp_agent_rules(&McpPaths::default())?;
                println!(
                    "Synced dual-AI MCP recognition rules:\n  Codex ({}) -> {}\n  Antigravity ({}) -> {}",
                    st.codex_configured, st.codex_path, st.agy_configured, st.agy_path
                );
            }
            McpAction::ImportAll => {
                let report = import_all_mcp_to_ssot(&McpPaths::default())?;
                println!(
                    "Imported: {:?}, Conflicts skipped: {:?}, Backups: {}",
                    report.imported, report.conflicts, report.backup_dir
                );
            }
            McpAction::Consolidate { id } => {
                let dest = consolidate_local_mcp(&McpPaths::default(), &id)?;
                println!("Consolidated `{id}` into single location: {dest}");
            }
        },
    }
    Ok(())
}
