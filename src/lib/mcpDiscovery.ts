import { useEffect } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { isTauriRuntime, listMcpInventory, mcpDiscovery } from "./api";
import type { McpDiscovery } from "../types";

export const mcpDiscoveryKey = ["mcpDiscovery"] as const;
export const mcpInventoryKey = ["mcp-inventory"] as const;

export function useMcpDiscovery() {
  return useQuery({
    queryKey: mcpDiscoveryKey,
    queryFn: () => mcpDiscovery(),
    staleTime: 5000,
    networkMode: "always",
    refetchOnWindowFocus: true,
  });
}

export function useMcpInventory() {
  return useQuery({
    queryKey: mcpInventoryKey,
    queryFn: listMcpInventory,
  });
}

export function useMcpNotifications() {
  const qc = useQueryClient();
  const discovery = useMcpDiscovery();
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const subscriptions = [
      listen<McpDiscovery>("duet://mcp-changed", ({ payload }) => {
        qc.setQueryData(mcpDiscoveryKey, payload);
        void qc.invalidateQueries({ queryKey: mcpInventoryKey });
      }),
      listen("duet://mcp-discovery-error", () => {
        qc.invalidateQueries({ queryKey: mcpDiscoveryKey });
      }),
    ];
    return () => {
      for (const sub of subscriptions) void sub.then((stop) => stop());
    };
  }, [qc]);
  return Object.keys(discovery.data?.pending ?? {}).length;
}
