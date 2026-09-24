# x-dict 架构方案：Linux 与 macOS

## 决策

桌面端采用 **Rust + GPUI + gpui-component**，CLI 采用 **clap**。词典解析、缓存和领域模型位于独立 Rust core；平台表现层只通过稳定的 core API 访问词典能力。

不再继续扩展当前 GPUix 原型。GPUix 可作为交互与词典兼容性的历史参考，但不属于正式架构。

`gpui-component` 是唯一的基础组件库。初始版本不引入 `gpui-kit`，以避免重叠的主题与组件约定；只有出现 `gpui-component` 无法满足的明确能力缺口时，才单独评估引入。

## 目标

- 覆盖 Linux 和 macOS 原生桌面端。
- 支持本地 MDict：`.mdx`、`.mdd` 与多分卷 `.1.mdd`、`.2.mdd` 等。
- 支持 CLI 与桌面端共享同一套查询、缓存、资源和重定向逻辑。
- 不依赖 Bun、Node、GPUix 或 N-API 运行时。
- 将平台差异限制在单独 adapter，不污染词典引擎与领域模型。
- 为未来 Web、MR 或其他表现层保留可复用的 Rust 核心。

## 非目标

- 不完整复刻原始 MDict HTML/CSS 的浏览器排版。
- 不执行字典携带的 JavaScript。
- 不直接加载任意远程资源。
- 初始版本不实现 Windows、移动端、WebXR 或 OpenXR。
- 不在同一个窗口混合 GPUix React tree 与 GPUI Rust view。

## Workspace

```text
x-dict/
├── Cargo.toml
├── crates/
│   ├── x-dict-domain/       # 纯领域类型与 DefinitionDocument
│   ├── x-dict-core/         # MDict、索引、资源、缓存、查询服务
│   ├── x-dict-cli/          # clap，直接依赖 x-dict-core
│   ├── x-dict-gpui/         # 与平台无关的 GPUI views
│   └── x-dict-platform/     # Linux/macOS platform services
├── apps/
│   └── desktop/             # 极薄的 application composition root
└── docs/
    └── architecture.md
```

依赖方向必须保持单向：

```text
x-dict-domain
      ↓
x-dict-core ───────────┬───────────────┐
      ↓                ↓               ↓
x-dict-cli        x-dict-gpui   future adapters
                         ↓
                  x-dict-platform
                         ↓
                    desktop app
```

`x-dict-core` 不得依赖 GPUI、`gpui-component`、`clap` 或目标操作系统 API。

## 领域模型

`x-dict-domain` 不做文件 IO、GPU 调用或异步 runtime 绑定。它定义词典内容的稳定语义模型。

```rust
pub struct DictionaryId(pub String);

pub struct LookupRequest {
    pub dictionary_ids: Vec<DictionaryId>,
    pub query: String,
}

pub struct LookupResponse {
    pub entries: Vec<DictionaryEntry>,
}

pub struct DictionaryEntry {
    pub dictionary: DictionaryMetadata,
    pub headword: String,
    pub document: DefinitionDocument,
}

pub enum DefinitionBlock {
    Headword(Headword),
    Paragraph(Vec<Inline>),
    Sense(Sense),
    Example(Example),
    List(Vec<ListItem>),
    Image(ResourceRef),
    Table(Table),
}

pub enum Inline {
    Text(String),
    Emphasis(Vec<Inline>),
    Phonetic(String),
    PartOfSpeech(String),
    CrossReference { label: String, target: String },
}
```

核心缓存的是 `DefinitionDocument`，不缓存 GPUI element。这样 CLI、桌面端和未来表现层可以独立实现渲染。

## x-dict-core

### 职责

- 扫描与管理词典目录。
- 打开 `.mdx`、`.mdd` 及分卷 `.mdd`。
- 支持当前词典集所需 MDict 2.0 与 `Encrypted="2"`。
- 解析 `@@@LINK=`、`entry://`、`sound://`。
- 用容错 HTML parser 将释义转换为 `DefinitionDocument`。
- 提供精确查询、前缀候选和词典选择。
- 管理索引、文件句柄、资源读取与缓存。

### 缓存

```rust
pub struct DictionaryService {
    catalog: DictionaryCatalog,
    open_dictionaries: HashMap<DictionaryId, Arc<OpenedDictionary>>,
    entry_cache: LruCache<LookupCacheKey, Arc<DefinitionDocument>>,
    resource_cache: LruCache<ResourceCacheKey, Arc<[u8]>>,
    suggestions_cache: LruCache<SuggestionCacheKey, Arc<[Suggestion]>>,
}
```

| 缓存 | Key | 值 | 策略 |
|---|---|---|---|
| 已打开词典 | `DictionaryId` | MDX index、MDD readers | 复用活跃词典；闲置项 LRU 关闭文件句柄。 |
| 词条释义 | 标准化 query + 词典集 | `Arc<DefinitionDocument>` | 256–1024 条起步；最终按内存预算调优。 |
| 前缀建议 | prefix + 词典集 | `Arc<[Suggestion]>` | 128–256 条；输入层防抖。 |
| MDD 资源 | 词典 ID + resource key | `Arc<[u8]>` | 32–64 MiB 起步；不永久缓存大图片或音频。 |

不变量：牛津 10 等大体积 MDD 分卷不得整体读取到内存。资源必须按 key 定位、按需解压和受预算约束缓存。

## 词典内容渲染

原始词典 HTML 是不可信输入。其私有 class、CSS、资源链接和非良构标记不能直接成为应用 UI 约束。

```text
原始 MDict HTML
       ↓
容错 HTML parser
       ↓
DefinitionDocument
       ├── DefinitionView（主路径）
       └── TextView（简单 HTML / Markdown 的辅助路径）
```

`DefinitionView` 使用 GPUI 原生布局，负责：

- 词头、音标、词性；
- 义项层级、编号、段落、例句、列表和表格；
- MDD 图片；
- `entry://` 的应用内跳词；
- 文本选择与复制；
- 对未知标签的可读文本降级；
- 统一的深浅色主题与字典排版 token。

`gpui-component::TextView` 是快速验证与简单内容的可选渲染器，不是 MDict 私有 HTML/CSS 的完整兼容层。外部 CSS 不直接执行；字典 JavaScript 与任意远程资源一律禁止。

## GPUI 表现层

`x-dict-gpui` 仅含平台无关的 views 和交互状态：

```text
Application
├── AppShell
│   ├── TitleBarAdapter
│   ├── SearchBar
│   ├── DictionarySelector
│   ├── SuggestionList
│   ├── DefinitionView
│   └── Status / Error surface
├── HistoryView
├── FavoritesView
└── SettingsView
```

优先使用 `gpui-component`：

- `Input`：词条搜索；
- `Menu` / popup：词典选择与操作；
- `Dialog`：目录选择与设置；
- `TextView`：简单文本内容；
- list 或 `DataTable`：词典管理、历史与收藏；
- theme tokens：色彩、字体、圆角、间距与深浅色主题。

不在初始版本引入 docking、IDE workspace 或第二套组件主题。

## 平台层

`x-dict-platform` 只包含真实的平台差异：

```rust
pub trait PlatformServices: Send + Sync {
    fn default_dictionary_directory(&self) -> Option<PathBuf>;
    fn application_data_directory(&self) -> anyhow::Result<PathBuf>;
    fn reveal_path(&self, path: &Path) -> anyhow::Result<()>;
    fn play_audio(&self, asset: &ResolvedResource) -> anyhow::Result<()>;
}
```

| 能力 | Linux | macOS |
|---|---|---|
| 默认词典目录 | `$XDG_DOCUMENTS_DIR/dict`，否则 `$HOME/Documents/dict` | `$HOME/Documents/dict` |
| 应用数据 | `$XDG_CONFIG_HOME/x-dict` | `~/Library/Application Support/x-dict` |
| 显示文件位置 | `xdg-open` 或 GPUI 平台 API | `open` 或 GPUI 平台 API |
| 标题栏 | 适配 Linux WM / Wayland / X11 | 预留 traffic-light safe area |
| 打包 | AppImage 优先；后续评估 Flatpak / deb | `.app` 与 DMG |

禁止在 `x-dict-domain` 或 `x-dict-core` 内散落 `cfg(target_os)` 分支。

## CLI

CLI 不依赖 GPUI：

```bash
x-dict hello
x-dict hello --dictionary "新牛津Beta_V2.4"
x-dict hello --format text
x-dict hello --format json
x-dict search hel --limit 20
x-dict dictionaries
```

```text
x-dict-cli
   ↓
clap
   ↓
DictionaryService
   ↓
x-dict-core
```

同一份 `DefinitionDocument` 输出为不同 adapter：

```text
DefinitionDocument
├── GPUI DefinitionView
├── PlainTextFormatter
└── JsonFormatter
```

## 实施阶段

### Phase 0：冻结 GPUix 原型

保留其作为兼容性与交互参考；不再向其投入功能。

### Phase 1：Rust core spike

在开发正式桌面 UI 前完成以下验证：

1. 新牛津查询 `hello`；
2. 牛津 10 多 MDD 分卷资源查询；
3. `Encrypted="2"`；
4. `@@@LINK=` 重定向；
5. HTML 转换为最小 `DefinitionDocument`；
6. 同词第二次查询命中 entry cache；
7. CLI 输出纯文本与 JSON。

任一关键词典格式不通过时，不进入 GPUI UI 重写。

### Phase 2：最小桌面端

- GPUI + `gpui-component`；
- 搜索、Enter 查询；
- 词典选择；
- 单词典 DefinitionView；
- Linux 与 macOS 构建、启动与查询验证。

### Phase 3：词典能力完善

- 多词典并行结果；
- MDD 图片；
- `entry://` 跳转；
- 发音资源；
- 历史、收藏与设置；
- 深浅色主题；
- 词典管理。

### Phase 4：打包与平台验收

Linux：Wayland 与 X11 各至少验证一次；确认 CJK fallback、长释义滚动与 AppImage 交付。

macOS：验证 Retina、traffic-light safe area、文件访问策略，以及 Apple Silicon 和 Intel 的打包策略。

## 验收标准

### Core

- 发现 `~/Documents/dict` 下全部词典。
- 新牛津、牛津 10、韦氏和 Collins 各成功查询至少一个已知词。
- 牛津 10 多分卷 MDD 资源命中。
- 相同查询第二次不发生 MDX record block 读取。
- 缓存达到预算后淘汰最旧项。
- 单个词典或词条解析失败不会使 GUI 或 CLI 退出。

### Linux 与 macOS

- 两端均可启动、选择词典、查词、滚动长释义和复制文本。
- 不依赖 GPUix、Bun、Node 或 N-API。
- CLI 不创建窗口。
- 未知词典 HTML 标签有可读降级。
- 不执行字典携带脚本，不加载任意远程资源。

## 未来表现层

未来 Web、MR 或 GPUix adapter 只能依赖 `x-dict-domain` 与 `x-dict-core`，不能令 core 反向依赖其 UI 组件或运行时。

```text
x-dict-core
├── GPUI desktop adapter
├── clap CLI adapter
├── future Web / MR adapter
└── optional GPUix adapter
```

共享的是词典引擎、缓存和 `DefinitionDocument`；不共享桌面 UI 组件或 renderer。
