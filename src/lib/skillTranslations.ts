import { useMemo } from "react";
import { queryOptions, useQueries } from "@tanstack/react-query";
import { isTauriRuntime, listSkills, translateSkillTexts } from "./api";
import { skillTranslationTexts } from "./skillGuide";
import type { SkillsInventory } from "../types";

export const inventoryQuery = queryOptions({
  queryKey: ["skills"],
  queryFn: listSkills,
  networkMode: "always",
  refetchOnWindowFocus: true,
});

export function translationQueries(inventory?: SkillsInventory) {
  if (!inventory || !isTauriRuntime()) return [];
  const texts = skillTranslationTexts([...inventory.userSkills, ...inventory.pluginSkills]);
  const batches: string[][] = [];
  for (let i = 0; i < texts.length; i += 32) batches.push(texts.slice(i, i + 32));
  return batches.map((batch) => queryOptions({
    queryKey: ["skillTranslations", batch],
    queryFn: () => translateSkillTexts(batch),
    networkMode: "always",
    staleTime: (query) => query.state.data?.status === "ready" ? Infinity : 15_000,
    retry: false,
    refetchOnWindowFocus: true,
  }));
}

export function useSkillTranslations(inventory?: SkillsInventory) {
  const queries = useMemo(() => translationQueries(inventory), [inventory]);
  const results = useQueries({ queries });
  const translations = new Map<string, string>();
  for (const result of results) {
    for (const [text, value] of Object.entries(result.data?.translations ?? {})) {
      translations.set(text, value);
    }
  }
  const busy = results.some((r) => r.isFetching);
  const incomplete = results.filter((r) => r.isError || r.data?.status !== "ready");
  const status = incomplete[0]?.data?.status;
  let message = "";
  if (busy) message = "正在本机翻译技能说明…";
  else if (status === "missingLanguages") {
    message = "请在系统设置 → 通用 → 语言与地区 → 翻译语言中下载英语和简体中文，完成后重试。";
  } else if (status === "unsupported") {
    message = "当前环境无法使用本机英译中（需要 macOS 26 或更高版本），未翻译的技能显示原文。";
  } else if (incomplete.length) {
    message = "部分技能暂时无法翻译，已保留原文。";
  }

  return {
    translations, message,
    retry: busy || !incomplete.length || status === "unsupported" ? undefined
      : () => { for (const result of incomplete) void result.refetch(); },
  };
}
