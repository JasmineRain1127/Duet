import { lazy, Suspense, useEffect, useRef, useState } from "react";
import {
  QueryClient,
  QueryClientProvider,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { CollaborationPage } from "./components/CollaborationPage";
import { OverviewHeader, OverviewPage, type HarnessView } from "./components/OverviewPage";
import { SettingsPage } from "./components/SettingsPage";
import { Sidebar } from "./components/Sidebar";
import { ToolsPage, type ToolsSubTab } from "./components/ToolsPage";
import { RULES_DRAFT_QUERY_KEY } from "./components/RulesTab";
import { WindowStatusBar } from "./components/WindowChrome";
import {
  fetchRefreshing,
  fetchSettings,
  fetchSnapshot,
  getRulesDraft,
  isTauriRuntime,
  saveSettings,
  subscribeSnapshotUpdates,
  triggerRefresh,
} from "./lib/api";
import { hasRulesDraft } from "./lib/rulesDraft";
import { useTheme } from "./lib/theme";
import type { DuetSettings, NavTab } from "./types";

const InsightsPage = lazy(() =>
  import("./components/insights/InsightsPage").then(({ InsightsPage }) => ({ default: InsightsPage })),
);

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      refetchOnWindowFocus: false,
      retry: 1,
    },
  },
});

function DuetShell() {
  const qc = useQueryClient();
  const [activeTab, setActiveTab] = useState<NavTab>("overview");
  const [initialToolsSubTab, setInitialToolsSubTab] = useState<ToolsSubTab>("skills");
  const restoredDraftRef = useRef(false);
  const [harness, setHarness] = useState<HarnessView>("all");
  const [isRefreshing, setIsRefreshing] = useState(false);
  const desktop = isTauriRuntime();
  const nativeGlass = desktop && navigator.userAgent.includes("Macintosh");
  const pagePadding = `px-4 sm:px-6 lg:px-7 ${nativeGlass ? "pt-2" : "pt-4"}`;
  const { mode, appearance, selectTheme } = useTheme(nativeGlass);

  const { data: rulesDraft } = useQuery({
    queryKey: RULES_DRAFT_QUERY_KEY,
    queryFn: getRulesDraft,
    staleTime: Infinity,
  });

  useEffect(() => {
    if (restoredDraftRef.current || rulesDraft === undefined) return;
    restoredDraftRef.current = true;
    if (hasRulesDraft(rulesDraft)) {
      setInitialToolsSubTab("rules");
      setActiveTab("tools");
    }
  }, [rulesDraft]);

  const { data: snapshot } = useQuery({
    queryKey: ["snapshot"],
    queryFn: fetchSnapshot,
    networkMode: "always",
    refetchOnWindowFocus: true,
  });

  const { data: settings } = useQuery({
    queryKey: ["settings"],
    queryFn: fetchSettings,
  });

  useEffect(() => {
    let active = true;
    fetchRefreshing()
      .then((busy) => {
        if (active) setIsRefreshing(busy);
      })
      .catch(() => {});

    let unlisten: (() => void) | undefined;
    subscribeSnapshotUpdates(
      (nextSnap) => {
        qc.setQueryData(["snapshot"], nextSnap);
      },
      (busy) => {
        setIsRefreshing(busy);
      },
    ).then((fn) => {
      if (active) {
        unlisten = fn;
      } else {
        fn();
      }
    });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [qc]);

  const refreshMutation = useMutation({
    networkMode: "always",
    mutationFn: () => triggerRefresh(true),
    onMutate: () => setIsRefreshing(true),
    onSuccess: (nextSnap) => {
      qc.setQueryData(["snapshot"], nextSnap);
      void qc.invalidateQueries({ queryKey: ["insights"] });
    },
    onSettled: () => setIsRefreshing(false),
  });

  const handleSaveSettings = async (next: DuetSettings) => {
    const saved = await saveSettings(next);
    qc.setQueryData(["settings"], saved);
  };

  return (
    <div data-native-glass={nativeGlass} className="duet-shell flex h-full w-full overflow-hidden text-ink">
      <Sidebar
        activeTab={activeTab}
        onSelect={(tab) => {
          setInitialToolsSubTab("skills");
          setActiveTab(tab);
        }}
        nativeGlass={nativeGlass}
      />
      <div className="flex min-w-0 flex-1 flex-col">
        {nativeGlass && <div className="h-8 shrink-0" data-tauri-drag-region="true" aria-hidden="true" />}
        {activeTab === "overview" && (
          <header className={`shrink-0 border-b border-divider pb-1.5 ${pagePadding}`}>
            <OverviewHeader harness={harness} onHarness={setHarness} />
          </header>
        )}
        <main
          key={activeTab}
          className={`glass-scroll min-h-0 flex-1 overflow-y-auto ${activeTab === "insights" ? "" : "pb-5"} ${pagePadding}`}
        >
          <div className="mx-auto min-h-full w-full max-w-[1680px]">
            {activeTab === "overview" && snapshot && (
              <OverviewPage
                snapshot={snapshot}
                isRefreshing={isRefreshing}
                harness={harness}
              />
            )}
            {activeTab === "overview" && !snapshot && (
              <div className="flex h-64 items-center justify-center text-sm text-muted">
                正在加载缓存数据...
              </div>
            )}
            {activeTab === "insights" && (
              <Suspense fallback={<div className="py-8 text-sm text-muted">正在加载使用洞察…</div>}>
                <InsightsPage />
              </Suspense>
            )}
            {activeTab === "tools" && <ToolsPage initialSubTab={initialToolsSubTab} />}
            {activeTab === "collaboration" && <CollaborationPage />}
            {activeTab === "settings" && settings && (
              <SettingsPage settings={settings} onSave={handleSaveSettings}
                themeMode={mode} onSelectTheme={selectTheme} />
            )}
          </div>
        </main>
        <WindowStatusBar
          quotas={snapshot?.quotas ?? []}
          localOnly={settings?.localOnlyAutoRefresh ?? false}
          isRefreshing={isRefreshing}
          onRefresh={() => refreshMutation.mutate()}
          refreshError={refreshMutation.isError ? String(refreshMutation.error)
            : snapshot?.warnings.find((w) => /^(Codex|Antigravity) (额度|用量读取失败)|^Codex 个人资料|^读取本机额度失败/.test(w)) ?? null}
          browserPreview={!desktop}
          themeMode={mode}
          appearance={appearance}
          onSelectTheme={selectTheme}
        />
      </div>
    </div>
  );
}

export default function App() {
  return (
    <QueryClientProvider client={queryClient}>
      <DuetShell />
    </QueryClientProvider>
  );
}
