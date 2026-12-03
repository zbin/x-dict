# x-dict 词典正文渲染架构 v3

状态：历史提议，记录 GPUI 原生 HTML 阅读器的设计。当前实现见 [x-dict architecture](../architecture.md)。

## 问题

当前路径把所有 MDict HTML 归一化为 `DefinitionDocument`，再由 GPUI 的通用 `DefinitionView` 重新排版：

```text
MDX HTML → DefinitionDocument → GPUI div/v_flex/img/Button
```

这个路径保留了词头、义项、例句、表格与图片等语义，却丢失词典 CSS、class、内联布局和资源尺寸语义。真实 Macmillan `close` 结果已经证明后果：发音图片占满首屏，变形表的列关系弱，词条层级不再接近原词典。

继续为 `DefinitionView` 添加词典特例会把通用渲染器变成不可维护的词典样式库，且仍无法还原未知词典的版式。

## 决策

桌面端保留 GPUI 应用壳，正文默认使用 GPUI 的受限 HTML 阅读器（`TextView::html`）。它渲染经 Core 清洗的标准 HTML 标签、表格、列表、链接与受限资源 URI；不执行 CSS、JavaScript 或任何主动内容。

```mermaid
flowchart LR
    M[MDX 原始 HTML] --> K[x-dict-core
重定向解析、HTML 清洗与 URL 重写]
    K -->|HtmlArticle| I[x-dict-kernel / IPC]
    I --> D[Desktop composition]
    D --> G[GPUI TextView::html]
    G -->|xdict:// 资源 URI| H[Desktop HttpClient]
    H -->|resource RPC| I
    G -->|entry:// 跳转事件| D
    D -->|lookup RPC| I
    S[GPUI Shell] -->|搜索、导航、历史、设置、状态| D
```

这保留 Kernel daemon + IPC + GPUI 单窗口模型，在 macOS、Linux X11 与 Linux Wayland 上行为一致，并且不引入第二事件循环、GTK 容器桥接或 `unsafe` 胶水。

`DefinitionDocument` 不删除：CLI、无 HTML 阅读器的平台以及兼容阅读模式继续使用它。`HtmlArticle` 不能承诺原词典 CSS 的像素级还原；它的目标是可靠恢复 HTML 语义、受约束图片和表格关系。若未来“Macmillan 原 CSS 保真”成为 macOS-only 产品要求，可在独立 feature 中评估 WKWebView/Wry；Linux 仍保持原生 HTML 路径。

## 责任边界

| 模块 | 新职责 | 明确不负责 |
|---|---|---|
| `x-dict-domain` | `HtmlArticle` 与内容表示类型 | HTML 解析、平台 HTTP |
| `x-dict-core` | 读取原始记录；解析重定向；生成 `DefinitionDocument` 与清洗、URL 重写后的 `HtmlArticle` | 网络访问、脚本执行、平台 UI |
| `x-dict-kernel` / `x-dict-ipc` | 按请求的正文格式返回条目；继续经 `resource` RPC 提供 MDD 数据 | 直接暴露词典文件或 HTTP 服务 |
| `x-dict-gpui` | 搜索、词典筛选、历史、结果状态，以及 `TextView::html` 正文元素 | 词典 IO、平台网络实现 |
| `apps/desktop` | 安装 dictionary-scheme `HttpClient`；把资源 URI 映射到 `resource` RPC；将 entry URI 回调成普通 lookup | 词典解析、信任原始 HTML |

正文不需要 `RendererHost` 或平台 child view。`x-dict-gpui` 仅接收 `HtmlArticle` 和阅读器链接回调；`apps/desktop` 注入 HTTP client，因此 UI 仍不接触 MDX/MDD 文件。

## 数据与协议

### 内容协商

`lookup` 请求增加正文表示偏好：

```rust
enum EntryFormat {
    Structured,
    HtmlArticle,
}
```

响应不再以无类型 `serde_json::Value` 承载正文，而是版本化的 tagged payload：

```rust
enum EntryContentDto {
    Structured { document: DefinitionDocument },
    HtmlArticle { article: HtmlArticleDto },
}
```

协议升至 v2。旧客户端协商 v1 时只接收 `Structured`；不会把未清洗 HTML 发送给任何客户端。

### `HtmlArticle`

`HtmlArticle` 是 renderer-ready 文档，而不是原始 MDX 字节。它包含：

```text
body_html       清洗、修复后的 article body；仅保留受支持 HTML 标签与属性
entry_id         本次词条实例的稳定标识
```

核心必须：

1. 先解析 `@@@LINK=` 重定向；最终词条才生成文档。
2. 删除 `script`、`style`、事件属性、`iframe`、`object`、`embed`、`form`、`meta`、`base` 及未知主动内容。
3. 保留标题、段落、列表、表格、图片、音标和受支持的文本语义；丢弃 class、inline style 与 CSS，因为跨平台阅读器不解释 CSS。
4. 删除外部、绝对、`data:`、`file:` 资源 URL。
5. 将图片 `src` 重写为 `xdict://resource/<dictionary-id>/<validated-key>`；资源 key 必须继续通过现有 `ResourceRef` 校验。
6. 保持 `entry://` / `entry:` 引用为 `xdict://entry?query=<percent-encoded-query>`，由阅读器回调转回普通 lookup。

不允许“把原始 HTML 原样塞进阅读器”。清洗与 URL 重写发生在 kernel/core，因而每个客户端和未来前端共享同一安全边界。图片宽度、object-fit、表格边界、表头与正文间距使用 `TextViewStyle` 的 theme token，而不是词典 CSS。
### DictionaryStyleProfile

`DictionaryStyleProfile` 是 Core 内建的、按词典元数据选择的声明式 `tag` / `id` / 完整 class token 到阅读语义角色的映射。首批内建 Profile 为 `Generic`、`Macmillan` 和 `Odecn`。

Profile 只能识别：

```text
Headword / HeaderMetadata / Sense / SenseLabel / Definition / Example
EnglishDefinition / ChineseDefinition / Discard
```

它不是 CSS：不能携带 stylesheet、style property、selector combinator、正则、脚本、URL 或资源权限。HTML tag/attribute/URI 白名单继续由 sanitizer 的静态常量控制；Profile 不能扩大任何安全表面。

词典特有的绝对定位编号、伪元素标记、导航列表或发音图片必须映射为上述语义，并由 x-dict 的原生阅读布局表达。不能恢复执行源 CSS。



### 资源与跳转

GPUI 阅读器只允许两类 dictionary-scheme URI：

```text
xdict://resource/<dictionary-id>/<resource-key>
xdict://entry?query=<percent-encoded-query>
```

- `xdict://resource` 由 desktop 安装的 `gpui::http_client::HttpClient` 处理：调用已有 `resource` RPC，返回 MIME 与二进制。阅读器永远不能读取 MDD、任意本地路径或网络 URL。
- `xdict://entry` 不经 HTTP client；链接激活回调把 query 写入 GPUI 输入状态并发起普通 lookup。
- 不安装通用 HTTP client，因此 `http:` / `https:`、文件 URI 和未知 scheme 请求失败。

## 平台实现

使用已有 `gpui-base::TextView::html` / `gpui-component::text::html`。该阅读器已经使用当前 lockfile 中的 `html5ever` / `markup5ever_rcdom`，支持标题、列表、表格、图片和链接，并且内置图片 `object_fit(Contain)` 与 `max_w(100%)` 约束。它明确不支持 CSS；这是跨平台一致性的产品边界。

Desktop 必须通过 `application().with_http_client(...)` 注入只处理 `xdict://resource` 的 HttpClient。当前 desktop 未安装 HttpClient，默认 `NullHttpClient` 会拒绝所有 URI 资源请求；这是图片迁移的唯一新增平台适配。

Wry/WKWebView 不进入默认架构：实测 Wry 在 macOS AppKit 句柄上可构建，但 GPUI Linux 提供 XCB / Wayland 句柄，而 Wry Linux `build()` 只接受 Xlib，Wayland 则要求 GTK container。将 WebView 设为默认正文会破坏 macOS/Linux 一致性，并引入双事件循环、系统 GTK 依赖或 `unsafe` bridge。

若未来产品明确要求 macOS 上像素级复刻原词典 CSS，可做独立、feature-gated 的 Wry Spike，且必须维持本路径作为 Linux 和失败回退；它不阻塞本架构交付。

## 迁移顺序

1. **原生视觉修复**：立即给现有 `DefinitionView` 图片加 `max_w` / `Contain`，并给表格添加列边界、表头样式和可横向阅读布局；这修复当前首屏破坏，且不等待协议迁移。
2. **内容模型**：增加 `HtmlArticle`、HTML sanitizer、资源与 entry URL 重写，以及恶意输入单元测试。
3. **IPC v2**：实现表示协商；v1 structured 路径保持不变。
4. **原生阅读器**：在 desktop 注入受限 HttpClient；x-dict-gpui 以 `TextView::html` 和 theme token 渲染 `HtmlArticle`，并接回 entry 链接。
5. **切换**：受支持 desktop 默认使用 HTML 阅读器；失败时显示兼容阅读模式并使用 `DefinitionView`。
6. **删除死代码**：HTML 阅读器成为默认后，删除仅为旧默认路径保留的重复图片加载逻辑；保留 structured 作为 CLI 与 fallback 合约。

## 验收

### 安全

- 恶意 `script`、事件属性、外部 URL、`@import`、`file:`、路径穿越资源 URL 都不能进入 renderer 或触发请求。
- WebView 无 JavaScript、无外部导航、无新窗口、无下载。
- 资源请求必须由 kernel 的词典 ID 与 `ResourceRef` 校验，不允许 WebView 文件系统读取。

### 行为

- `entry://` / `entry:` 链接仍更新 GPUI 搜索输入并查询目标词条。
- 图片、音频图标和 CSS 背景资源通过现有 kernel `resource` RPC 加载。
- UI 重启不重新加载词典；desktop 从不直接读取 MDX/MDD。
- CLI 默认结构化输出不受 IPC v2 迁移影响。

### 视觉

对 Macmillan `close`、包含复杂表格的条目、图片条目、长条目，在 macOS 和 Linux 各捕获真实窗口：

- 发音图等 source-sized 资源不挤占首屏。
- 变形表列、词头、词性与义项层级保持原词典的可读关系。
- 首屏有词头和至少一条实际释义，不只显示装饰资源。
- 900×600、深色主题、滚动和词典切换均可用。

截图只用于视觉回归；安全与交互必须由协议、core 单测及原生自动化断言证明。
