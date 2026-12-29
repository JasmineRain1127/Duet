// Run with node --test tests/rulesDraft.test.mjs on Node 22.18+.
import test from "node:test";
import assert from "node:assert/strict";
import {
  EMPTY_RULES_DRAFT,
  clearSavedRuleDraft,
  hasRulesDraft,
  initialSelectedAgyFile,
  resolveVisibleRules,
  selectAgyDraftFile,
  updateAgyDraft,
  updateCodexDraft,
} from "../src/lib/rulesDraft.ts";

const diskPair = {
  codexPath: "~/.codex/AGENTS.md",
  codexContent: "saved codex",
  agyFiles: [
    { filename: "GEMINI.md", path: "~/.gemini/config/rules/GEMINI.md" },
    { filename: "custom.md", path: "~/.gemini/config/rules/custom.md" },
  ],
  selectedAgyFile: "GEMINI.md",
  agyPath: "~/.gemini/config/rules/GEMINI.md",
  agyContent: "saved gemini",
};

test("未保存规则草稿可跨关窗重开保留并还原所选文件", () => {
  let draft = updateCodexDraft(
    EMPTY_RULES_DRAFT,
    "unsaved codex draft",
    diskPair.codexContent,
    "custom.md",
  );
  draft = updateAgyDraft(draft, "custom.md", "unsaved custom draft", "saved custom");
  assert.equal(hasRulesDraft(draft), true);
  assert.equal(initialSelectedAgyFile(draft), "custom.md");

  // Reopen window -> RulesTab mounts with restored draft + disk pair
  const customDiskPair = {
    ...diskPair,
    selectedAgyFile: "custom.md",
    agyContent: "saved custom",
  };
  const view = resolveVisibleRules(draft, customDiskPair, initialSelectedAgyFile(draft));
  assert.equal(view.activeAgyFile, "custom.md");
  assert.equal(view.codexText, "unsaved codex draft");
  assert.equal(view.agyText, "unsaved custom draft");
  assert.equal(view.codexDirty, true);
  assert.equal(view.agyDirty, true);
});

test("单侧保存仅清除该侧草稿，保留另一侧未保存修改", () => {
  let draft = updateCodexDraft(
    EMPTY_RULES_DRAFT,
    "unsaved codex",
    diskPair.codexContent,
    "GEMINI.md",
  );
  draft = updateAgyDraft(draft, "GEMINI.md", "unsaved agy", diskPair.agyContent);

  draft = clearSavedRuleDraft(draft, "codex", null);
  assert.equal(hasRulesDraft(draft), true);
  assert.equal(draft.codexContent, null);
  assert.equal(draft.agyContents["GEMINI.md"], "unsaved agy");

  draft = clearSavedRuleDraft(draft, "antigravity", "GEMINI.md");
  assert.equal(hasRulesDraft(draft), false);
  assert.deepEqual(draft, EMPTY_RULES_DRAFT);
});

test("手动改回磁盘原文后自动清空草稿，不影响普通关窗行为", () => {
  let draft = updateCodexDraft(
    EMPTY_RULES_DRAFT,
    "temp edit",
    diskPair.codexContent,
    "GEMINI.md",
  );
  assert.equal(hasRulesDraft(draft), true);

  draft = updateCodexDraft(
    draft,
    diskPair.codexContent,
    diskPair.codexContent,
    "GEMINI.md",
  );
  assert.equal(hasRulesDraft(draft), false);
  assert.equal(draft.selectedAgyFile, null);
  assert.equal(selectAgyDraftFile(draft, "custom.md").selectedAgyFile, null);
});
