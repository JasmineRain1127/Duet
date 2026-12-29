import { useEffect, useState } from "react";
import { Blocks, FileText, Server } from "lucide-react";
import { cn } from "../lib/format";
import { useMcpDiscovery } from "../lib/mcpDiscovery";
import { useSkillDiscovery } from "../lib/skillDiscovery";
import { McpTab } from "./McpTab";
import { RulesTab } from "./RulesTab";
import { SkillsTab } from "./SkillsTab";

export type ToolsSubTab = "skills" | "mcp" | "rules";

export function ToolsPage({ initialSubTab = "skills" }: { initialSubTab?: ToolsSubTab }) {
  const [subTab, setSubTab] = useState<ToolsSubTab>(initialSubTab);

  useEffect(() => {
    if (initialSubTab === "rules") {
      setSubTab("rules");
    }
  }, [initialSubTab]);
  const { data: skillDisc } = useSkillDiscovery();
  const { data: mcpDisc } = useMcpDiscovery();
  const pendingSkills = Object.keys(skillDisc?.pending ?? {}).length;
  const pendingMcp = Object.keys(mcpDisc?.pending ?? {}).length;

  const tabs: Array<{ id: ToolsSubTab; label: string; icon: typeof Blocks; badge?: number }> = [
    { id: "skills", label: "Skills", icon: Blocks, badge: pendingSkills },
    { id: "mcp", label: "MCP 服务器", icon: Server, badge: pendingMcp },
    { id: "rules", label: "规则对照", icon: FileText },
  ];

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-[21px] font-semibold tracking-tight text-ink">
            工具库
          </h1>
          <p className="mt-0.5 text-xs text-muted">
            管理 Codex 与 Antigravity 的技能、连接和规则
          </p>
        </div>

        <div className="glass-inset inline-flex flex-wrap gap-1 p-1" role="group" aria-label="工具分类">
          {tabs.map((t) => {
            const Icon = t.icon;
            const active = subTab === t.id;
            return (
              <button
                key={t.id}
                type="button"
                aria-pressed={active}
                onClick={() => setSubTab(t.id)}
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition-colors",
                  active
                    ? "glass-primary"
                    : "text-secondary hover:text-ink",
                )}
              >
                <Icon className="h-3.5 w-3.5" />
                {t.label}
                {(t.badge ?? 0) > 0 && (
                  <span
                    className={cn(
                      "rounded-full px-1.5 text-[10px] leading-4",
                      active ? "bg-white/25 text-white" : "bg-info-solid text-white",
                    )}
                  >
                    {t.badge}
                  </span>
                )}
              </button>
            );
          })}
        </div>
      </div>

      {subTab === "skills" && <SkillsTab />}
      {subTab === "mcp" && <McpTab />}
      {subTab === "rules" && <RulesTab />}
    </div>
  );
}
