// Display-only summaries. Keep identifiers, descriptions and files unchanged.
type SkillInfo = {
  id: string;
  name: string;
  description: string;
  pluginName?: string;
};

export type SkillGuide = {
  title: string;
  summary: string;
  category: string;
  example?: string;
  automatic?: boolean;
};

const guides = new Map<string, SkillGuide>([
  ["paper-review", {"title": "论文自审与返修", "summary": "检查论证有没有漏洞、证据够不够，也能逐条核对审稿意见和你的回复。", "category": "论文与写作", "example": "帮我找出实验章中最可能被审稿人质疑的三处。"}],
  ["paper-expression-editor", {"title": "中文论文润色", "summary": "已有初稿时，改善措辞、段落衔接和学术语气，保留原意与证据。", "category": "论文与写作", "example": "润色这段讨论，保留数字和结论范围。"}],
  ["anti-defensive-writing", {"title": "突出论文贡献", "summary": "找出哪里过度解释局限、像实验流水账，帮你把贡献讲清楚。", "category": "论文与写作", "example": "这段摘要有没有反复自我辩护的地方？只标出来。"}],
  ["shuorenhua", {"title": "去掉 AI 腔", "summary": "把中英文里的套话和生硬表达改自然，也可以只指出问题。", "category": "论文与写作", "example": "把这段组会发言改成我能直接说出口的话。"}],
  ["cs-literature/literature_search_arxiv", {"title": "检索 arXiv 论文", "summary": "按主题找预印本、看摘要，获取论文全文。", "category": "论文与写作"}],
  ["cs-literature/literature_search_openalex", {"title": "查论文和引用关系", "summary": "在 OpenAlex 查论文、作者和研究机构，梳理相关研究。", "category": "论文与写作"}],
  ["zotero/zotero", {"title": "查本机文献库", "summary": "连接本机 Zotero，搜索已收藏的论文和条目。", "category": "论文与写作"}],
  ["memhub-recall", {"title": "找回过去的决定", "summary": "从本地 MemHub 查之前说过的偏好、项目背景和决定。", "category": "知识与协作", "example": "回忆一下我上次定下的项目协作要求。"}],
  ["personal-knowledge", {"title": "查个人知识库", "summary": "在本地 Obsidian 笔记中搜索、阅读和整理资料，适合找自己已经记过的内容。", "category": "知识与协作", "example": "找出知识库中关于模型对比的笔记，列出出处。"}],
  ["codex-bridge", {"title": "让反重力找 Codex 协作", "summary": "反重力可以把任务交给 Codex、读取回复并继续追问，减少手动复制。", "category": "知识与协作", "example": "请 Codex 独立审查这次改动，把结论带回来。"}],
  ["plan/plan", {"title": "一起梳理计划", "summary": "先澄清目标和取舍，整理决定、待确认问题及后续步骤。", "category": "知识与协作"}],
  ["pages/maintain-space", {"title": "更新工作空间", "summary": "根据新资料更新 ChatGPT 工作空间或页面里的旧内容。", "category": "知识与协作"}],
  ["pages/manage-schedules", {"title": "管理定时任务", "summary": "查看和调整工作空间页面上的定期更新安排。", "category": "知识与协作"}],
  ["pages/organize-space", {"title": "整理页面目录", "summary": "调整 ChatGPT 工作空间里各个页面的结构和位置。", "category": "知识与协作"}],
  ["pages/page-comments", {"title": "处理页面评论", "summary": "查看并回复页面里的讨论，处理评论中提出的事项。", "category": "知识与协作"}],
  ["pages/write-page", {"title": "编辑共享页面", "summary": "在 ChatGPT Pages 中创建、修改页面或保存笔记。", "category": "知识与协作"}],
  ["pptx-deck-craft", {"title": "制作汇报 PPT", "summary": "把论文或材料整理成演示文稿，安排每页讲什么、图表怎么摆。", "category": "文档与演示", "example": "把这篇论文整理成十分钟的组会汇报。"}],
  ["documents/documents", {"title": "编辑 Word 文档", "summary": "读写 Word、修订和批注，检查导出的页面效果。", "category": "文档与演示"}],
  ["pdf/pdf", {"title": "阅读与检查 PDF", "summary": "提取 PDF 内容、制作文件，核对图表、分页和排版。", "category": "文档与演示"}],
  ["presentations/presentations", {"title": "制作演示文稿", "summary": "创建或修改幻灯片，可处理已有演示文件。", "category": "文档与演示"}],
  ["spreadsheets/spreadsheets", {"title": "分析与制作表格", "summary": "汇总数据、编写公式和制作图表，适合 Excel 等表格文件。", "category": "文档与演示"}],
  ["spreadsheets/excel-live-control", {"title": "操作已打开的 Excel", "summary": "通过已连接的 Excel 会话直接修改当前工作簿。", "category": "文档与演示"}],
  ["visualize/visualize", {"title": "交互式图解", "summary": "把抽象原理或数据做成可调节的图示，方便比较不同条件。", "category": "文档与演示"}],
  ["video-tool/video-understanding", {"title": "理解视频内容", "summary": "从视频中找关键画面、总结内容，回答某段发生了什么。", "category": "文档与演示"}],
  ["google-drive/google-docs", {"title": "编辑谷歌文档", "summary": "在已连接的 Google Docs 里创建或修改文档。", "category": "文档与演示"}],
  ["google-drive/google-drive", {"title": "整理谷歌云盘", "summary": "查找文件、整理文件夹、查看或管理共享权限。", "category": "文档与演示"}],
  ["google-drive/google-drive-comments", {"title": "处理云盘评论", "summary": "在谷歌文档、表格等文件里回复或解决评论。", "category": "文档与演示"}],
  ["google-drive/google-sheets", {"title": "谷歌在线表格", "summary": "读取、分析或修改 Google Sheets 中指定的表格区域。", "category": "文档与演示"}],
  ["google-drive/google-slides", {"title": "谷歌在线幻灯片", "summary": "创建或编辑 Google Slides，沿用现有模板的设计。", "category": "文档与演示"}],
  ["template-creator/template-creator", {"title": "保存常用模板", "summary": "把常用文档、表格或幻灯片格式做成以后可复用的模板技能。", "category": "文档与演示"}],
  ["karpathy-guidelines", {"title": "约束 AI 改代码", "summary": "让 AI 先讲清假设，只改必要的地方，并用测试确认结果。", "category": "编程与调试", "example": "修复倒计时错误，其他功能保持原样，并补一个测试。"}],
  ["github/github", {"title": "查看 GitHub 项目", "summary": "查仓库、问题单和合并请求，了解开发进展。", "category": "编程与调试"}],
  ["github/gh-address-comments", {"title": "处理代码评审意见", "summary": "找出合并请求中尚未解决的意见，并逐项处理。", "category": "编程与调试"}],
  ["github/gh-fix-ci", {"title": "排查自动测试失败", "summary": "查看 GitHub Actions 失败日志，定位原因并拟定修复方案。", "category": "编程与调试"}],
  ["github/yeet", {"title": "提交代码并发起评审", "summary": "确认改动范围后提交、推送分支并创建草稿合并请求。", "category": "编程与调试"}],
  ["superpowers/brainstorming", {"title": "梳理需求", "summary": "编码前讨论需求、约束和实现方案，明确要做的功能。", "category": "编程与调试"}],
  ["superpowers/dispatching-parallel-agents", {"title": "并行分工", "summary": "把彼此独立的任务分给多个 AI 同时处理。", "category": "编程与调试"}],
  ["superpowers/executing-plans", {"title": "照计划执行", "summary": "按已有开发计划分步实现，在关键节点检查结果。", "category": "编程与调试"}],
  ["superpowers/finishing-a-development-branch", {"title": "完成开发分支", "summary": "测试通过后整理分支，决定如何合并、提交评审或保留成果。", "category": "编程与调试"}],
  ["superpowers/receiving-code-review", {"title": "判断评审建议", "summary": "核对别人提的修改意见是否正确，避免照单全收。", "category": "编程与调试"}],
  ["superpowers/requesting-code-review", {"title": "发起代码审查", "summary": "在功能完成或合并前，请另一个审查者检查改动。", "category": "编程与调试"}],
  ["superpowers/subagent-driven-development", {"title": "分任务开发", "summary": "按计划把开发任务交给子代理，逐项实现和审查。", "category": "编程与调试"}],
  ["superpowers/systematic-debugging", {"title": "系统排查故障", "summary": "复现错误、收集证据、缩小范围，寻找真正原因。", "category": "编程与调试"}],
  ["superpowers/test-driven-development", {"title": "先写测试再开发", "summary": "先写出会失败的测试，再改代码让测试通过。", "category": "编程与调试"}],
  ["superpowers/using-git-worktrees", {"title": "隔离开发目录", "summary": "为不同任务创建单独的 Git 工作目录，减少互相干扰。", "category": "编程与调试"}],
  ["superpowers/using-superpowers", {"title": "选择开发流程", "summary": "帮助 AI 判断该使用哪一种 Superpowers 开发技能。", "category": "编程与调试"}],
  ["superpowers/verification-before-completion", {"title": "交付前验证", "summary": "在宣称完成前实际运行检查，核对输出是否支持结论。", "category": "编程与调试"}],
  ["superpowers/writing-plans", {"title": "编写开发计划", "summary": "把明确的需求拆成可执行步骤，列出要改的文件和验证方法。", "category": "编程与调试"}],
  ["superpowers/writing-skills", {"title": "编写和测试技能", "summary": "创建或修改 Skill，并检查它能否在合适的任务中起作用。", "category": "编程与调试"}],
  ["product-design/audit", {"title": "界面体验审查", "summary": "找出操作流程里难懂、费力或容易出错的地方。", "category": "网页与设计"}],
  ["product-design/design-qa", {"title": "检查原型质量", "summary": "检查设计原型的布局、交互和显示问题。", "category": "网页与设计"}],
  ["product-design/get-context", {"title": "梳理设计需求", "summary": "在画界面前弄清产品目标、用户和使用场景。", "category": "网页与设计"}],
  ["product-design/ideate", {"title": "探索界面方案", "summary": "生成多个视觉方向，便于比较排版和风格。", "category": "网页与设计"}],
  ["product-design/image-to-code", {"title": "把设计图做成页面", "summary": "根据截图或设计稿实现可操作的前端界面。", "category": "网页与设计"}],
  ["product-design/index", {"title": "选择产品设计工具", "summary": "Product Design 的入口，按你的目标选择后续设计流程。", "category": "网页与设计"}],
  ["product-design/research", {"title": "调研用户体验", "summary": "从已有反馈和资料中提炼用户最常遇到的问题。", "category": "网页与设计"}],
  ["product-design/share", {"title": "分享设计原型", "summary": "使用部署工具发布可运行的原型，供别人查看。", "category": "网页与设计"}],
  ["product-design/url-to-code", {"title": "根据网址制作前端", "summary": "参考现有网页的布局和交互，制作可运行的本地前端。", "category": "网页与设计"}],
  ["product-design/user-context", {"title": "管理设计偏好", "summary": "查看或维护产品设计工具保存的用户背景和偏好。", "category": "网页与设计"}],
  ["sites/sites", {"title": "制作网站", "summary": "建立落地页、个人主页或其他可发布的网站。", "category": "网页与设计"}],
  ["sites/sites-remix", {"title": "改版已有网站", "summary": "从已有 Sites 项目衍生一个新版本。", "category": "网页与设计"}],
  ["modern-web-guidance-plugin/chrome-extensions", {"title": "开发浏览器扩展", "summary": "编写、调试和发布 Chrome 浏览器扩展。", "category": "网页与设计"}],
  ["modern-web-guidance-plugin/modern-web-guidance", {"title": "查网页开发规范", "summary": "编写网页时核对浏览器功能、兼容性与推荐做法。", "category": "网页与设计"}],
  ["chrome-devtools-plugin/chrome-devtools", {"title": "调试网页", "summary": "用 Chrome 开发者工具检查页面、操作浏览器和分析性能。", "category": "网页与设计"}],
  ["chrome-devtools-plugin/a11y-debugging", {"title": "检查无障碍体验", "summary": "检查键盘操作、焦点、界面标签和读屏体验。", "category": "网页与设计"}],
  ["chrome-devtools-plugin/cookie-debugging", {"title": "排查登录状态", "summary": "检查 Cookie 和会话设置，定位登录失效等问题。", "category": "网页与设计"}],
  ["chrome-devtools-plugin/debug-optimize-lcp", {"title": "优化首屏速度", "summary": "找出页面主要内容显示太慢的原因并提出改进。", "category": "网页与设计"}],
  ["chrome-devtools-plugin/inspect-in-devtools", {"title": "查看页面细节", "summary": "在开发者工具里定位具体元素、样式或网络请求。", "category": "网页与设计"}],
  ["chrome-devtools-plugin/memory-leak-debugging", {"title": "排查内存泄漏", "summary": "分析网页或 Node.js 程序的内存为何持续增长。", "category": "网页与设计"}],
  ["chrome-devtools-plugin/troubleshooting", {"title": "修复调试工具连接", "summary": "处理开发者工具无法连接、找不到页面等问题。", "category": "网页与设计"}],
  ["hatch-pet", {"title": "制作 Codex 动画宠物", "summary": "把设定或参考图做成桌面宠物，检查动作、朝向和打包格式。", "category": "环境与扩展", "example": "检查这套宠物素材的动画帧是否完整。"}],
  ["work-pets/create-pet", {"title": "创建 Work 宠物", "summary": "为 ChatGPT Work 制作、检查、上传或启用动画宠物。", "category": "环境与扩展"}],
  ["work-pets/pets", {"title": "管理 Work 宠物", "summary": "查看、切换、下载或删除 ChatGPT Work 里的宠物。", "category": "环境与扩展"}],
  ["work-pets/update-pet", {"title": "更新已有宠物", "summary": "检查或修复已有的 Work 宠物，预览并更新版本。", "category": "环境与扩展"}],
  ["plugin-management/plugin-management", {"title": "管理插件", "summary": "查找插件、检查依赖与权限，管理已连接的工具。", "category": "环境与扩展"}],
  ["pinland-for-codex/pinland", {"title": "显示 Mac 任务提醒", "summary": "把 Codex 任务状态接到 Pinland，在 Mac 刘海区域显示提醒。", "category": "环境与扩展"}],
  ["cs-literature/credentials", {"title": "检查文献工具凭据", "summary": "帮助文献插件确认所需的密钥是否已配置，避免泄露密钥。", "category": "环境与扩展"}],
  ["cs-literature/uv", {"title": "准备 Python 环境", "summary": "为依赖 uv 的技能检查或安装这个 Python 包管理器。", "category": "环境与扩展"}],
  ["google-developer-knowledge/retrieving-developer-knowledge", {"title": "查谷歌开发文档", "summary": "查阅并整理 Google 官方开发文档，解决技术疑问。", "category": "环境与扩展"}],
  ["openai-templates/artifact-template-analytics-dashboard", {"title": "数据看板", "summary": "用电子表格模板集中展示核心指标与趋势。", "category": "现成模板"}],
  ["openai-templates/artifact-template-business-review", {"title": "业务复盘", "summary": "用幻灯片模板汇报业务结果、问题和下一步计划。", "category": "现成模板"}],
  ["openai-templates/artifact-template-design-report", {"title": "设计报告", "summary": "用文档模板记录设计背景、方案和结论。", "category": "现成模板"}],
  ["openai-templates/artifact-template-experiment-analysis", {"title": "实验分析", "summary": "用文档模板整理实验设计、结果和结论。", "category": "现成模板"}],
  ["openai-templates/artifact-template-financial-budget", {"title": "财务预算", "summary": "用表格模板整理预算、收入和支出。", "category": "现成模板"}],
  ["openai-templates/artifact-template-investment-committee-memo", {"title": "投委会备忘录", "summary": "用文档模板整理投资项目资料和讨论事项。", "category": "现成模板"}],
  ["openai-templates/artifact-template-legal-memorandum", {"title": "法律备忘录", "summary": "用文档模板组织事实、问题和法律分析。", "category": "现成模板"}],
  ["openai-templates/artifact-template-market-trends-report", {"title": "市场趋势报告", "summary": "用幻灯片模板展示市场变化和主要发现。", "category": "现成模板"}],
  ["openai-templates/artifact-template-minimal-letterhead", {"title": "简约信纸", "summary": "用带抬头的简洁文档模板写正式信函。", "category": "现成模板"}],
  ["openai-templates/artifact-template-operating-calendar", {"title": "运营日历", "summary": "用表格模板安排活动日期和负责人。", "category": "现成模板"}],
  ["openai-templates/artifact-template-operating-review", {"title": "运营复盘", "summary": "用幻灯片模板汇报运营指标、变化和改进事项。", "category": "现成模板"}],
  ["openai-templates/artifact-template-project-kickoff", {"title": "项目启动会", "summary": "用幻灯片模板说明目标、分工和时间安排。", "category": "现成模板"}],
  ["openai-templates/artifact-template-project-tracker", {"title": "项目进度表", "summary": "用电子表格跟踪任务、负责人、截止日期和完成状态。", "category": "现成模板"}],
  ["openai-templates/artifact-template-sales-pipeline", {"title": "销售进度表", "summary": "用表格模板跟踪商机和销售进展。", "category": "现成模板"}],
  ["openai-templates/artifact-template-simple-dark-mode", {"title": "深色演示模板", "summary": "用简洁深色样式制作幻灯片。", "category": "现成模板"}],
  ["openai-templates/artifact-template-simple-light-mode", {"title": "浅色演示模板", "summary": "用简洁浅色样式制作幻灯片。", "category": "现成模板"}],
  ["openai-templates/artifact-template-strategy-memorandum", {"title": "战略备忘录", "summary": "用文档模板梳理目标、选项与决策依据。", "category": "现成模板"}],
  ["openai-templates/artifact-template-system-design", {"title": "系统设计文档", "summary": "用文档模板说明软件架构、组件关系和设计取舍。", "category": "现成模板"}],
  ["openai-templates/artifact-template-team-alignment", {"title": "团队共识会", "summary": "用幻灯片模板对齐团队目标、职责与优先级。", "category": "现成模板"}],
  ["openai-templates/artifact-template-three-statement-forecast", {"title": "三表预测", "summary": "用电子表格模板组织利润表、资产负债表和现金流量表的预测。", "category": "现成模板"}],
]);

// Some plugins also bundle a copy of an existing personal skill.
const pluginCopies = new Map([
  ["migrated-settings/anti-defensive-writing", "anti-defensive-writing"],
  ["migrated-settings/karpathy-guidelines", "karpathy-guidelines"],
  ["personal-knowledge/personal-knowledge", "personal-knowledge"],
]);

function curatedGuide(skill: SkillInfo) {
  const key = skill.pluginName ? skill.pluginName + "/" + skill.id : skill.id;
  return guides.get(pluginCopies.get(key) ?? key);
}

export type SkillTranslations = ReadonlyMap<string, string>;

function titleSource(skill: SkillInfo) {
  return skill.name.replace(/[-_]+/g, " ").trim();
}

const han = /\p{Script=Han}/u;
const encoder = new TextEncoder();

// Only send metadata to the native translator. The original slug remains the identifier.
export function skillTranslationTexts(skills: SkillInfo[]) {
  const texts = new Set<string>();
  for (const skill of skills) {
    if (curatedGuide(skill)) continue;
    for (const text of [skill.description.trim(), titleSource(skill)]) {
      if (!han.test(text) && /[a-zA-Z]{2}/.test(text) && encoder.encode(text).length <= 32768) {
        texts.add(text);
      }
    }
  }
  return [...texts];
}

export function skillGuide(skill: SkillInfo, translations?: SkillTranslations): SkillGuide | undefined {
  const manual = curatedGuide(skill);
  if (manual || !translations) return manual;
  const title = translations.get(titleSource(skill));
  const summary = translations.get(skill.description.trim());
  const hasTitle = title && han.test(title);
  const hasSummary = summary && han.test(summary);
  if (!hasTitle && !hasSummary) return;
  return {
    title: hasTitle ? title : skill.name,
    summary: hasSummary ? summary : skill.description,
    category: "系统翻译",
    automatic: true,
  };
}

export function matchesSkill(skill: SkillInfo, query: string, translations?: SkillTranslations) {
  const search = query.trim().toLowerCase();
  if (!search) return true;
  const guide = skillGuide(skill, translations);
  const text = [skill.id, skill.name, skill.description, skill.pluginName,
    guide?.title, guide?.summary, guide?.category, guide?.example].join(" ").toLowerCase();
  return search.split(/\s+/).every(word => text.includes(word));
}
