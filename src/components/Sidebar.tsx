import { BarChart3, Blocks, ChartNoAxesCombined, ListChecks, Settings2 } from "lucide-react";
import { DuetIcon } from "./BrandIcons";
import { useMcpNotifications } from "../lib/mcpDiscovery";
import { useSkillNotifications } from "../lib/skillDiscovery";
import { cn } from "../lib/format";
import type { NavTab } from "../types";

const primaryNavItems = [
  { id: "overview", label: "额度与用量", icon: BarChart3 },
  { id: "insights", label: "使用洞察", icon: ChartNoAxesCombined },
  { id: "tools", label: "工具库", icon: Blocks },
  { id: "collaboration", label: "协作空间", icon: ListChecks },
] as const;

const settingsNavItem = { id: "settings", label: "设置", icon: Settings2 } as const;

function NavButton({
  id,
  label,
  icon: Icon,
  active,
  badge,
  onSelect,
}: {
  id: NavTab;
  label: string;
  icon: typeof BarChart3;
  active: boolean;
  badge?: number;
  onSelect: (tab: NavTab) => void;
}) {
  return (
    <button
      type="button"
      aria-current={active ? "page" : undefined}
      title={label}
      onClick={() => onSelect(id)}
      className={cn(
        "flex w-full items-center gap-2.5 rounded-lg border px-2.5 py-2 text-left text-xs font-medium transition-colors max-sm:justify-center max-sm:px-0",
        active
          ? "border-edge bg-tint-selected text-ink"
          : "border-transparent text-secondary hover:bg-tint-hover hover:text-ink",
      )}
    >
      <Icon className={cn("size-4 shrink-0", active && "text-info")} aria-hidden="true" />
      <span className="max-sm:sr-only">{label}</span>
      {badge !== undefined && badge > 0 && (
        <span
          className="ml-auto rounded-full bg-info-solid px-1.5 text-[10px] leading-4 text-white"
          aria-label={`${badge} 个新工具待处理`}
        >
          {badge}
        </span>
      )}
    </button>
  );
}

export function Sidebar({ activeTab, onSelect, nativeGlass }: {
  activeTab: NavTab;
  onSelect: (tab: NavTab) => void;
  nativeGlass: boolean;
}) {
  const pendingSkills = useSkillNotifications();
  const pendingMcp = useMcpNotifications();
  const pending = pendingSkills + pendingMcp;
  return (
    <aside className="glass-sidebar flex w-52 shrink-0 select-none flex-col border-r border-edge max-sm:w-14">
      {nativeGlass && <div className="h-11 shrink-0" data-tauri-drag-region="true" aria-hidden="true" />}
      <div className={cn("flex min-w-0 items-center gap-2.5 px-3.5 max-sm:justify-center max-sm:px-0", nativeGlass ? "pt-1" : "pt-4")}>
        <DuetIcon className="size-9 rounded-[10px] p-1.5" />
        <div className="max-sm:sr-only">
          <p className="text-sm font-semibold tracking-tight text-ink">Duet</p>
          <p className="mt-0.5 whitespace-nowrap text-[11px] text-muted">Codex × Antigravity</p>
        </div>
      </div>

      <nav className="glass-scroll mt-5 min-h-0 flex-1 space-y-1 overflow-y-auto px-2.5 pb-3 max-sm:px-1.5" aria-label="主导航">
        {primaryNavItems.map(({ id, label, icon }) => (
          <NavButton
            key={id}
            id={id}
            label={label}
            icon={icon}
            active={id === activeTab}
            badge={id === "tools" ? pending : undefined}
            onSelect={onSelect}
          />
        ))}
      </nav>

      <div className="shrink-0 border-t border-divider px-2.5 py-2.5 max-sm:px-1.5">
        <NavButton
          id={settingsNavItem.id}
          label={settingsNavItem.label}
          icon={settingsNavItem.icon}
          active={activeTab === settingsNavItem.id}
          onSelect={onSelect}
        />
      </div>
    </aside>
  );
}
