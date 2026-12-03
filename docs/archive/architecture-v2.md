# x-dict 架构方案 v2：App Kernel 与 UI 前端分离

状态：历史设计稿。当前实现见 [x-dict architecture](../architecture.md)。

## 目标

1. 词典加载、缓存、目录扫描、配置管理由长期运行的 **App Kernel** 守护进程持有；UI 客户端可以随时启动、退出、重启，词典不重新加载。
2. GPUI 桌面端只是纯 UI 前端，通过 IPC 调用 kernel。
3. 搜索栏与词典内容在同一视图，但按"查询区 + 内容区"分层布局；释义内容使用结构化样式渲染，不再是无差别纯文本。
4. 词典样式差异通过统一的样式模型表达，由 UI 决定呈现。

## 进程拓扑

```mermaid
graph LR
    U[用户] --> G[GPUI 桌面客户端<br/>x-dict-desktop]
    U --> C[CLI x-dict]
    G -- IPC (UDS + JSON-RPC) --> K[App Kernel<br/>x-dict-kernel daemon]
    C -- 进程内 API 或一次性 IPC --> K
    K --> D1[牛津 10 .mdx/.mdd×4]
    K --> D2[新牛津 .mdx/.mdd]
    K --> D3[韦氏/Collins/...]
```

- **x-dict-kernel**：独立 daemon 进程。启动时加载配置、发现词典、打开 MDict 文件、构建缓存，然后监听 Unix Domain Socket。空闲超时（默认 30 分钟无客户端连接）自动退出；下次客户端启动时通过 socket 探测，不存在则自动 spawn。
- **x-dict-desktop**：GPUI 前端。启动时通过 UDS 连接 kernel；若 socket 不存在则 spawn `x-dict-kernel` 子进程并等待 ready。
- **x-dict-cli**：短生命周期命令。优先走 daemon IPC（享受热缓存）；`--no-daemon` 时在进程内直接构建 `DictionaryService`，行为与现在一致。
- Windows 支持推迟到 Phase 4，届时 UDS 换 Named Pipe，协议层不变。

## IPC 选型：JSON-RPC 2.0 over UDS

选 JSON-RPC 而非 gRPC 的理由：

1. 消息频率低（查词、建议），非吞吐敏感；JSON 序列化开销可忽略。
2. 零代码生成、schema 即 Rust 类型（serde），调试时 `socat`/`nc` 可直连。
3. 依赖最少：`serde_json` 已在依赖树中，UDS 是 std 标准库能力；只需引入 `jsonrpsee` 级别的薄封装甚至手写 dispatch（首选手写：方法表 + serde 枚举，约 200 行，无新依赖）。
4. gRPC 的优势（流式、多语言 stub、跨机）当前均不需要；引入 Tonic 会拉入 tonic/prost/tower 一整条依赖链，违背 core 零重依赖原则。

协议要点：

- 传输：UDS stream，一连接一 JSON-RPC 消息流，`Content-Length` 前缀分帧（LSP 风格），天然支持后续扩展通知（进度、状态推送）。
- 握手：连接后 kernel 返回 `{ "protocol": 1, "kernel_version": "...", "dictionaries_loaded": N }`；protocol 不匹配则客户端报错退出。
- 并发：客户端可开多连接或复用连接发 id 并发的 request；kernel 端每连接一个读循环 + 线程池处理（`DictionaryService` 已是 `Mutex` 内部同步，安全共享）。

## RPC 方法（protocol v1）

```rust
// x-dict-kernel/src/rpc.rs
#[derive(Deserialize)] #[serde(tag = "method", content = "params")]
pub enum Request {
    #[serde(rename = "lookup")]       Lookup      { ids: Vec<String>, query: String },
    #[serde(rename = "suggest")]      Suggest     { ids: Vec<String>, prefix: String, limit: usize },
    #[serde(rename = "resource")]     Resource    { dictionary_id: String, key: String },
    #[serde(rename = "dictionaries")] Dictionaries,
    #[serde(rename = "config.get")]   ConfigGet,
    #[serde(rename = "config.set")]   ConfigSet   { dictionary_dirs: Vec<String> },
    #[serde(rename = "reload")]       Reload,
}

#[derive(Serialize)] #[serde(untagged)]
pub enum Response {
    Lookup(LookupReportDto),      // 含 DefinitionDocument，非拍平文本
    Suggest(SuggestionReportDto),
    Resource { base64: String, mime: String },
    Dictionaries(Vec<DictionaryDto>),
    Config(ConfigDto),
    Reload { loaded: usize },
}
```

关键决策：

- **`DefinitionDocument` 直接跨进程传输**（serde 已支持），客户端拿到结构化文档自行渲染。这是样式差异可见的前提；当前桌面把文档拍平成字符串的做法在 kernel 架构下必须废弃。
- `resource` 返回 base64 + MIME；客户端已有 `Image::from_bytes` 解码路径。MDD 大资源不经过 entry cache 之外再缓存（客户端可加磁盘缓存，后续优化）。
- `config.set` 由 kernel 持久化 TOML 并热重载词典；这是设置窗口保存的新路径——配置文件权威在 kernel 一侧，客户端不再直接写配置文件。

## Crate 布局

```text
crates/
├── x-dict-domain/     # 不变：DefinitionDocument 等
├── x-dict-core/       # 不变：MDict IO + DictionaryService（kernel 的引擎）
├── x-dict-kernel/     # 新：daemon。config + catalog + service + UDS server + RPC dispatch
├── x-dict-ipc/        # 新：协议类型（Request/Response DTO）、JSON-RPC 分帧、客户端连接
├── x-dict-cli/        # 改：默认走 IPC，--no-daemon 退化进程内
└── x-dict-gpui/       # 改：纯 UI，删除词典 IO
apps/desktop/          # 改：连接管理 + 结构化渲染
```

依赖方向（单向）：

```text
x-dict-domain ← x-dict-core ← x-dict-kernel ← (守护运行)
       ↑             ↑
       └── x-dict-ipc（协议类型复用 domain/core DTO）
              ↑
      x-dict-cli / x-dict-gpui / apps/desktop
```

`x-dict-kernel` 不被 UI 依赖；UI 只依赖 `x-dict-ipc`。这保证 kernel 可以替换（未来 gRPC/WebSocket）而不触碰 UI。

## Kernel 生命周期

```
客户端启动
  → connect(uds_path)
  ├─ 成功 → 握手 → 使用
  └─ ENOENT → spawn("x-dict-kernel", [--config, ...])
       → 轮询 connect（100ms × 50 次 = 5s 超时）
       → 超时报错："词典服务启动失败"

kernel 空闲策略：
  所有连接关闭后启动 30min 计时器 → 无新连接则退出
  （用 launchd/systemd 保持常驻是用户可选配置，不属于默认行为）

uds 路径：$XDG_RUNTIME_DIR/x-dict.sock 或 /tmp/x-dict-$UID.sock
```

配置变更路径：设置窗口 `Save` → `config.set` RPC → kernel 写 TOML + 热重载 → 返回新词典列表 → 客户端更新 UI。**客户端永远不写配置文件**。

## UI 设计修正

### 搜索页布局

搜索栏与释义内容保留在同一窗口（词典产品的标准形态），但分层明确：

```text
┌──────────────────────────────────────────────┐
│ [搜索输入 ____________] [搜索]  [词典设置]     │ ← 查询区（固定）
├──────────────────────────────────────────────┤
│ 结果状态 / 词典切换 chips                      │
│ ┌──────────────────────────────────────────┐ │
│ │ 释义内容（结构化渲染，可滚动）              │ │ ← 内容区（flex_1 + min_h_0 + 滚动）
│ │  headword  /həˈləʊ/  noun                │ │
│ │  1. 义项（编号、粗体词性、段落）            │ │
│ │     例句（斜体/缩进） + 中文翻译（muted）   │ │
│ │  [图片]                                   │ │
│ └──────────────────────────────────────────┘ │
└──────────────────────────────────────────────┘
```

### 释义样式模型（替换拍平文本）

`DefinitionBlock` 已携带结构，UI 侧建立唯一映射：

| Domain | GPUI 呈现 |
|---|---|
| `Headword` | 大字号粗体 + 音标 muted + 词性 tag |
| `Sense` | 编号列布局，嵌套缩进 |
| `Paragraph` | 正文字号，`line_height` 1.6 |
| `Example.content` | 正文；`translation` 用 `muted_foreground` 次行 |
| `Emphasis` | 粗体/斜体 text style |
| `CrossReference` | 按钮样式文本，点击发起 `lookup(target)`（entry:// 跳转闭环） |
| `Image` | `img()` + `ImageSource::Image`，按资源 MIME |
| `List` | 项目符号布局 |
| `Table` | 网格布局或逐行文本 |

所有颜色取 `cx.theme()` 语义 token，无硬编码。这一步同时消灭当前 `[image: …]`、`Example: …` 拍平文本。

### 中文界面

所有 UI 文案以中文为主（已有设置窗口先例），错误信息尽量中文，协议/日志保留英文。

## 实施阶段

### Phase A：kernel + IPC 骨架
1. 新建 `x-dict-ipc`（协议类型 + 分帧 + 连接）与 `x-dict-kernel`（daemon + RPC dispatch）。
2. `config.set` 热重载；UDS 生命周期（spawn/握手/空闲退出）。
3. CLI 接 IPC，`--no-daemon` 保留进程内路径。

### Phase B：桌面迁移
4. desktop 删除本地 `DictionaryService`/配置写入，改 IPC 客户端。
5. `DefinitionView` 重写为结构化渲染（上表映射），删除拍平文本格式化函数。
6. 设置窗口改 `config.set` RPC，词典列表来自 `dictionaries` RPC。

### Phase C：打磨
7. CrossReference 跳词、空闲退出、Windows Named Pipe 评估。

### 明确不做
- 不引入 gRPC/tonic。
- kernel 不做 HTTP/局域网暴露（本地单用户场景，UDS 权限即安全边界）。
- 不在 kernel 内做音频播放（后续 `sound://` 时由客户端处理）。

## 风险

| 风险 | 缓解 |
|---|---|
| JSON 序列化大文档（韦氏长释义）增加延迟 | 单词 <100KB 级别，UDS 本地吞吐 >1GB/s，可忽略 |
| daemon spawn 竞态（多客户端同时首次启动） | spawn 后 connect 重试幂等；kernel 启动时 flock socket 路径 |
| kernel 崩溃导致客户端不可用 | 客户端连接断开时自动重启 kernel 一次；错误状态可见 |
| 迁移期 CLI 双路径行为不一致 | `--no-daemon` 与 IPC 共享同一 `DictionaryService` 代码，测试覆盖两条路径 |
