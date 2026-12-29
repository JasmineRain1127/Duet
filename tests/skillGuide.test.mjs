import test from "node:test";
import assert from "node:assert/strict";
import { matchesSkill, skillGuide, skillTranslationTexts } from "../src/lib/skillGuide.ts";

const pet = { id: "hatch-pet", name: "hatch-pet", description: "Create animated pets" };

test("个人技能保留原文，可按用途、分类、英文原文或示例查询", () => {
  const original = {...pet};
  assert.equal(skillGuide(pet).title, "制作 Codex 动画宠物");
  for (const query of [" 宠物  打包 ", "HATCH-PET", "Animated", "环境与扩展", "动画帧"]) {
    assert.ok(matchesSkill(pet, query));
  }
  assert.deepEqual(pet, original);
});

test("插件按来源区分，未知条目保持原文", () => {
  const plugin = {id: "audit", name: "audit", description: "Audit the UI", pluginName: "product-design"};
  assert.ok(matchesSkill(plugin, "product-design 体验"));
  assert.equal(skillGuide({...plugin, pluginName:"other"}), undefined);
  assert.equal(skillGuide({...plugin, pluginName:undefined}), undefined);
  assert.equal(skillGuide({...pet, id:"new-id"}), undefined);
  assert.ok(matchesSkill({...pet, id:"new-id"}, "new-id"));
  assert.equal(skillGuide({...pet, id:"__proto__"}), undefined);
});

test("自动翻译只提取缺失的英文元数据，保留手写指南且跨插件去重", () => {
  const fresh = { id: "new", name: "paper-reviewer", description: " Review a paper. ", body: "Never translate me" };
  const texts = skillTranslationTexts([
    pet, fresh, { ...fresh, pluginName: "demo" },
    { id: "zh", name: "中文", description: "检查 PDF 缺页" },
    { id: "limit", name: "123", description: "a".repeat(32769) },
  ]);
  assert.deepEqual(texts, ["Review a paper.", "paper reviewer"]);
  const translations = new Map([["Create animated pets", "机器译文"]]);
  assert.equal(skillGuide(pet, translations).title, "制作 Codex 动画宠物");
});

test("新技能中英文都能搜索，更新简介时不显示旧译文", () => {
  const skill = {id:"new", name:"paper_reviewer", description:"Review a paper."};
  const translations = new Map([["paper reviewer", "论文审稿人"], ["Review a paper.", "审阅论文。"]]);
  const guide = skillGuide(skill, translations);
  assert.ok(guide.automatic);
  assert.equal(guide.title, "论文审稿人");
  assert.equal(guide.summary, "审阅论文。");
  assert.equal(guide.example, undefined);
  assert.ok(matchesSkill(skill, "审阅 paper_reviewer", translations));
  const updated = {...skill, description: "Review a book."};
  assert.equal(skillGuide(updated, translations).summary, updated.description);
  assert.equal(matchesSkill(updated, "审阅论文", translations), false);
  assert.equal(skillGuide(skill, new Map()), undefined);
});

test("专有名词保留原样，只有可用的中文译文才展示", () => {
  const skill = {id:"foo", name:"Foo", description:"Manage files."};
  const translations = new Map([["Foo", "Foo"]]);
  assert.equal(skillGuide(skill, translations), undefined);
  translations.set("Manage files.", "管理文件。");
  assert.equal(skillGuide(skill, translations).title, "Foo");
  assert.equal(skillGuide(skill, translations).summary, "管理文件。");
});
