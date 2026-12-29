import { useEffect } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { isTauriRuntime, skillDiscovery } from "./api";
import { inventoryQuery, translationQueries } from "./skillTranslations";
import type { SkillDiscovery } from "../types";

export const discoveryKey = ["skillDiscovery"] as const;

export function useSkillDiscovery() {
  return useQuery({
    queryKey: discoveryKey,
    queryFn: () => skillDiscovery(),
    staleTime: 5000,
    networkMode: "always",
    refetchOnWindowFocus: true,
  });
}

// Mounted with the sidebar, so a discovery reaches the user on any page.
export function useSkillNotifications() {
  const qc = useQueryClient();
  const discovery = useSkillDiscovery();
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const subscriptions = [
      listen<SkillDiscovery>("duet://skills-changed", ({ payload }) => {
        qc.setQueryData(discoveryKey, payload);
        // A new personal skill can arrive while the tools page is closed.
        if (qc.getQueryCache().find(inventoryQuery)?.isActive()) {
          void qc.invalidateQueries({ queryKey: inventoryQuery.queryKey });
          return;
        }
        void qc.fetchQuery(inventoryQuery).then((inventory) => {
          for (const query of translationQueries(inventory)) void qc.prefetchQuery(query);
        }).catch(() => {
          // The tools page shows the inventory error and lets the user refresh.
        });
      }),
      listen("duet://skill-discovery-error", () => {
        qc.invalidateQueries({ queryKey: discoveryKey });
      }),
    ];
    return () => {
      for (const sub of subscriptions) void sub.then((stop) => stop());
    };
  }, [qc]);
  return Object.keys(discovery.data?.pending ?? {}).length;
}
