use crate::ToolKind;
use jieba_rs::Jieba;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WordCloud {
    messages: usize,
    labels: Vec<String>,
    words: Vec<Word>,
    warnings: Vec<String>,
}

#[derive(Serialize)]
struct Word {
    text: String,
    count: usize,
    group: usize,
    links: Vec<(usize, usize)>,
}

// The webview picks the subset that fits at legible sizes, including when zoomed.
const MAX_CANDIDATES: usize = 180;

// Keep identifiers, random English strings and pasted code out of the vocabulary.
// Unknown Chinese strings, names and place names aren't eligible either.
const TECH: &str = "AI Codex Antigravity Duet Gemini ChatGPT OpenAI Claude Google OpenLoops
    Git GitHub Python Java JavaScript TypeScript Vue React Tauri Rust macOS
    Windows Linux Ubuntu Android iOS Docker Markdown LaTeX SQL SQLite API SVG
    HTML CSS JSON PDF PPT Word Excel Blender Unity CUDA GPU CPU SSH CLI MCP UI
    UX Token Skills Skill Agent Figma Vite Node PyTorch Xcode";
const STOP: &str = "东西 事情 方面 时候 地方 问题 情况 部分 关系 结果 意思 感觉 这个 那个
    这样 现在 之前 之后 目前 下面 上面 前面 后面 需要 方式 方法 内容 工作
    过程 时间 状态 信息 一下 效果 话题 助手 用户 任务 具体 一些 可能 分别
    选择 原因 直接 样子 其他 里面 位置 意见 还有 作用 文字 朋友 今天 明天
    方案 操作 功能 需求 细节 场景里 整体 一点 当前 这里 说明 目标 技术
    计划 形式 能力 进度 逻辑 模式 全部 自动 实际 建议 记录 结论 整理 确认
    检查 分析 使用 生成 第二 第一 这些 是否 账户 用户名 默认 一样
    有点 对应 办法 检查一下 当前任务";
const CUSTOM: &str = "词云 账本 智能体 反重力 子代理 提示词 论文 建模 渲染 贴图 组会 审稿
    交互 排版 预览 部署 接口 测试 训练 数据集 预测 分词 缓存 性能 动画
    算法 加密 解密 对话 项目 会话 模型 代码 设计 配色 额度 用量 编码 软件
    工具";

pub(super) struct Builder {
    segmenter: Jieba,
    stop: HashSet<&'static str>,
    tech: HashMap<String, &'static str>,
    counts: HashMap<String, usize>,
    first: HashMap<String, usize>,
    repeated: HashSet<String>,
    sessions: HashMap<(ToolKind, String), usize>,
    documents: Vec<BTreeSet<String>>,
}

fn han(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
}

impl Builder {
    pub fn new() -> Self {
        let mut segmenter = Jieba::new();
        for word in CUSTOM.split_whitespace() {
            segmenter.add_word(word, Some(30000), Some("n"));
        }
        Self {
            segmenter,
            stop: STOP.split_whitespace().collect(),
            tech: TECH
                .split_whitespace()
                .map(|t| (t.to_ascii_lowercase(), t))
                .collect(),
            counts: HashMap::new(),
            first: HashMap::new(),
            repeated: HashSet::new(),
            sessions: HashMap::new(),
            documents: Vec::new(),
        }
    }

    pub fn add(&mut self, provider: ToolKind, session: &str, input: &str) {
        let mut terms = BTreeSet::new();
        let mut fenced = false;
        let mut left = 4096usize;
        for line in input.lines().map(str::trim) {
            if line.starts_with("```") || line.starts_with("~~~") {
                fenced = !fenced;
                continue;
            }
            if fenced
                || line.starts_with(['<', '{', '[', '>', '$', '#'])
                || line.contains("-----BEGIN")
            {
                continue;
            }
            let lower = line.to_ascii_lowercase();
            if [
                "password",
                "密钥",
                "密码",
                "口令",
                "secret",
                "bearer ",
                "token=",
                "api_key",
                "sk-",
                "验证码",
                "私钥",
            ]
            .iter()
            .any(|p| lower.contains(p))
            {
                continue;
            }
            if line.len() > 3000 || left == 0 {
                continue;
            }
            left = left.saturating_sub(line.len());
            for chunk in line.split('`').step_by(2).flat_map(str::split_whitespace) {
                if chunk.contains(['@', '/', '\\', '=', '{', '}', '<', '>', '_'])
                    || chunk.contains("://")
                {
                    continue;
                }
                for text in chunk.split(|c: char| !han(c)).filter(|s| s.len() >= 6) {
                    for part in self.segmenter.tag(text, false) {
                        if matches!(part.tag, "n" | "vn" | "nz")
                            && (2..=5).contains(&part.word.chars().count())
                            && !self.stop.contains(part.word)
                        {
                            terms.insert(part.word.to_owned());
                        }
                    }
                }
                for text in chunk
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                    .filter(|s| s.len() >= 2)
                {
                    if let Some(word) = self.tech.get(&text.to_ascii_lowercase()) {
                        terms.insert(
                            match *word {
                                "Skills" => "Skill",
                                v => v,
                            }
                            .to_owned(),
                        );
                    }
                }
            }
        }
        let next = self.sessions.len();
        let sid = *self
            .sessions
            .entry((provider, session.to_owned()))
            .or_insert(next);
        for word in &terms {
            *self.counts.entry(word.clone()).or_default() += 1;
            if *self.first.entry(word.clone()).or_insert(sid) != sid {
                self.repeated.insert(word.clone());
            }
        }
        self.documents.push(terms);
    }

    pub fn finish(self, warnings: Vec<String>) -> WordCloud {
        let mut words: Vec<_> = self
            .counts
            .into_iter()
            .filter(|(text, n)| *n >= 3 && self.repeated.contains(text))
            .map(|(text, count)| Word {
                text,
                count,
                links: Vec::new(),
                group: 0,
            })
            .collect();
        words.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.text.cmp(&b.text)));
        words.truncate(MAX_CANDIDATES);
        let n = words.len();
        let indices: HashMap<_, _> = words
            .iter()
            .enumerate()
            .map(|(i, word)| (word.text.as_str(), i))
            .collect();
        let mut pairs = vec![vec![0; n]; n];
        for doc in &self.documents {
            let mut seen = Vec::<usize>::new();
            for &i in doc.iter().filter_map(|term| indices.get(term.as_str())) {
                for &j in &seen {
                    pairs[i][j] += 1;
                    pairs[j][i] += 1;
                }
                seen.push(i);
            }
        }
        for i in 0..n {
            let mut links: Vec<_> = (0..n)
                .filter(|&j| pairs[i][j] > 0)
                .map(|j| (j, pairs[i][j]))
                .collect();
            links.sort_by_key(|&(j, c)| (std::cmp::Reverse(c), j));
            words[i].links = links;
        }
        // Choose three frequent but distinct anchors, then group by normalized
        // co-occurrence. The UI uses actual anchor terms as the legend.
        let similarity = |i: usize, j: usize| {
            pairs[i][j] as f64 / ((words[i].count * words[j].count) as f64).sqrt()
        };
        let mut anchors = Vec::<usize>::new();
        for _ in 0..n.min(3) {
            let score = |i: usize| {
                let similarity = anchors.iter().map(|&a| similarity(i, a)).fold(0., f64::max);
                (1. - similarity).powi(2) * (words[i].count as f64).sqrt()
            };
            if let Some(index) = (0..n)
                .rev()
                .filter(|i| !anchors.contains(i))
                .max_by(|&i, &j| score(i).total_cmp(&score(j)))
            {
                anchors.push(index);
            }
        }
        let groups: Vec<_> = (0..n)
            .map(|i| {
                if let Some(g) = anchors.iter().position(|&a| a == i) {
                    return g;
                }
                let mut best = (i % anchors.len(), 0.);
                for (g, &a) in anchors.iter().enumerate() {
                    let sim = similarity(i, a);
                    if sim > best.1 {
                        best = (g, sim);
                    }
                }
                best.0
            })
            .collect();
        for (word, g) in words.iter_mut().zip(groups) {
            word.group = g;
        }
        let labels = anchors.iter().map(|&i| words[i].text.clone()).collect();
        WordCloud {
            messages: self.documents.len(),
            words,
            labels,
            warnings,
        }
    }
}
