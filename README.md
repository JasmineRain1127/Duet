<p align="center">
  <img src="src/assets/duet-icon.svg" width="86" height="86" alt="Duet" />
</p>

<h1 align="center">Duet</h1>
<p align="center">在 macOS 菜单栏查看 Codex 和 Antigravity 的额度与用量，管理两端的工具和规则。</p>
<p align="center"><a href="#从源码运行">从源码运行</a> · <a href="#数据与权限">数据与权限</a> · <a href="THIRD_PARTY_NOTICES.md">第三方声明</a></p>

## 功能

| 页面 | 可以做什么 |
| --- | --- |
| 额度与用量 | 在菜单栏查看剩余额度、重置时间和阈值提醒。按日期比较两端的 Token 用量和预估费用。 |
| 使用洞察 | 按项目查看消息、会话、活跃时段和工具调用，区分主会话与子任务。在本机生成中文消息词云。 |
| 工具库 | 比较 Skills 和 MCP 的安装状态，选择要共享的工具，核对冲突，编辑两端的规则。 |
| 协作空间 | 只读展示外部协作任务的进度。任务和对话仍在各自的客户端里处理。 |

Duet 是独立的社区项目。实时额度依赖本机已登录的相应客户端或命令行工具。使用记录不完整时，统计也会有缺口。费用根据可用价表估算，实际扣费以服务商账单为准。

## 从源码运行

当前主要面向 macOS。准备好带有 Swift 编译器和 macOS SDK 的 Xcode 工具链、Rust 稳定版、Node.js 和 pnpm。验证环境使用 Rust 1.95、Node.js 26 和 pnpm 11。可选的技能说明本机翻译需要 macOS 26、对应 SDK 和已安装的语言包。

```sh
git clone https://github.com/JasmineRain1127/Duet.git
cd Duet
pnpm install --frozen-lockfile
pnpm tauri dev
```

按需安装和登录 `codex` 或 `agy`。只想查看命令行选项，可以先运行 `cargo run --locked -p duet-cli -- --help`。要在本机生成应用包，运行 `pnpm tauri build --bundles app`。

### 协作数据与桥接

协作空间读取外部程序写入的 `~/Library/Application Support/DuetBridge/projects/<project-id>/view/progress.json`。没有对应数据时，页面会显示空状态。[读取逻辑与示例](crates/duet-core/src/collaboration.rs)说明了进度文件的字段和校验方式。

此仓库包含桌面端、命令行工具和进度读取逻辑。双端自动配对、调度和 Beads 任务执行需要另行部署。设置里的可选 [codex-agy-bridge](https://github.com/varadfromeast/codex-agy-bridge) 入口会为 Codex 配置外部 MCP 服务，运行它需要 `uvx` 和 `agy`。单独启用这一项无法产生完整的协作进度数据。

## 数据与权限

- **本地读取**　Duet 读取当前用户的客户端配置、账号信息、会话记录和用量日志。使用洞察按需在本机处理消息。词云取自全部历史消息，可能包含项目名或其他敏感词，分享屏幕前可以隐藏。
- **本地写入**　数据库、设置和工具状态存放在 `~/.duet/`。不同构建的 Duet 会访问同一份数据。共享、安装、删除工具或保存规则会修改本机配置，可能涉及 `~/.codex/` 和 `~/.gemini/`。新增工具的自动共享默认关闭，启用前请核对来源、命令参数和环境变量。
- **网络访问**　应用会获取 [Models.dev](https://models.dev/) 的公开价表。额度查询可通过已登录的客户端联网，自动刷新策略可在设置中调整。PINland 本地记录需要单独授权。可选桥接通过 `uvx` 运行外部软件包。
- **反馈问题**　请用合成数据复现。不要提交原始会话、配置目录、登录凭据、数据库或含私人信息的截图。

## 开发与验证

前端使用 React 和 TypeScript，桌面端使用 Tauri 2。数据解析和同步逻辑在 [duet-core](crates/duet-core) 中，桌面集成在 [src-tauri](src-tauri) 中，[duet-cli](crates/duet-cli) 提供命令行入口。

```sh
node --test tests/*.test.mjs
pnpm build
cargo test --locked -p duet-core -p duet-cli
cargo test --locked -p duet --lib
```

额度解析测试使用[合成样本](crates/duet-core/tests/fixtures/agy_usage.json)。需要读取本机真实用量的集成测试默认跳过。

## 许可与致谢

Duet 原创代码采用 [MIT 许可](LICENSE)。感谢 [codexU](https://github.com/shanggqm/codexU)、[CC Switch](https://github.com/farion1231/cc-switch) 和 [CodexBar](https://github.com/steipete/CodexBar) 对额度解析、用量统计和工具管理的帮助。消息词云采用 [jieba-rs](https://github.com/messense/jieba-rs) 分词，界面使用 [Lucide](https://github.com/lucide-icons/lucide) 图标。

具体改编位置、上游版本、版权声明、外部集成和直接依赖见[第三方声明](THIRD_PARTY_NOTICES.md)。
