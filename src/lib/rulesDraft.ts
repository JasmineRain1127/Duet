import type { RulesDraft, RulesPair, ToolKind } from "../types";

export const EMPTY_RULES_DRAFT: RulesDraft = {
  selectedAgyFile: null,
  codexContent: null,
  agyContents: {},
};

export function hasRulesDraft(draft: RulesDraft | null | undefined): boolean {
  if (!draft) return false;
  return draft.codexContent !== null || Object.keys(draft.agyContents).length > 0;
}

export function normalizeRulesDraft(draft: RulesDraft): RulesDraft {
  if (!hasRulesDraft(draft)) {
    return {
      selectedAgyFile: null,
      codexContent: null,
      agyContents: {},
    };
  }
  return {
    selectedAgyFile: draft.selectedAgyFile,
    codexContent: draft.codexContent,
    agyContents: { ...draft.agyContents },
  };
}

export function initialSelectedAgyFile(draft: RulesDraft | null | undefined): string {
  if (draft?.selectedAgyFile) {
    return draft.selectedAgyFile;
  }
  const firstDirty = draft ? Object.keys(draft.agyContents)[0] : undefined;
  return firstDirty ?? "GEMINI.md";
}

export function updateCodexDraft(
  draft: RulesDraft,
  nextContent: string,
  savedContent: string | undefined,
  selectedAgyFile: string,
): RulesDraft {
  const codexContent =
    savedContent !== undefined && nextContent === savedContent ? null : nextContent;
  return normalizeRulesDraft({
    selectedAgyFile,
    codexContent,
    agyContents: { ...draft.agyContents },
  });
}

export function updateAgyDraft(
  draft: RulesDraft,
  filename: string,
  nextContent: string,
  savedContent: string | undefined,
): RulesDraft {
  const agyContents = { ...draft.agyContents };
  if (savedContent !== undefined && nextContent === savedContent) {
    delete agyContents[filename];
  } else {
    agyContents[filename] = nextContent;
  }
  return normalizeRulesDraft({
    selectedAgyFile: filename,
    codexContent: draft.codexContent,
    agyContents,
  });
}

export function selectAgyDraftFile(draft: RulesDraft, filename: string): RulesDraft {
  if (!hasRulesDraft(draft)) {
    return normalizeRulesDraft(draft);
  }
  return {
    selectedAgyFile: filename,
    codexContent: draft.codexContent,
    agyContents: { ...draft.agyContents },
  };
}

export function clearSavedRuleDraft(
  draft: RulesDraft,
  tool: ToolKind,
  filename: string | null,
): RulesDraft {
  const agyContents = { ...draft.agyContents };
  let codexContent = draft.codexContent;
  if (tool === "codex") {
    codexContent = null;
  } else {
    delete agyContents[filename ?? "GEMINI.md"];
  }
  return normalizeRulesDraft({
    selectedAgyFile: draft.selectedAgyFile,
    codexContent,
    agyContents,
  });
}

export function resolveVisibleRules(
  draft: RulesDraft,
  rulesPair: RulesPair | undefined,
  selectedAgyFile: string,
) {
  const activeAgyFile = selectedAgyFile || rulesPair?.selectedAgyFile || "GEMINI.md";
  const hasCodexDraft = draft.codexContent !== null;
  const hasAgyDraft = Object.prototype.hasOwnProperty.call(draft.agyContents, activeAgyFile);
  const codexText = hasCodexDraft
    ? (draft.codexContent ?? "")
    : (rulesPair?.codexContent ?? "");
  const agyText = hasAgyDraft
    ? draft.agyContents[activeAgyFile]
    : (rulesPair?.agyContent ?? "");
  const codexDirty =
    hasCodexDraft &&
    (rulesPair === undefined || draft.codexContent !== rulesPair.codexContent);
  const agyDirty =
    hasAgyDraft &&
    (rulesPair === undefined || draft.agyContents[activeAgyFile] !== rulesPair.agyContent);

  return {
    activeAgyFile,
    codexText,
    agyText,
    codexDirty,
    agyDirty,
  };
}
