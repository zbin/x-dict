import { mount, Overlay, Scroll, signal, Text, token, View, type Bounds, type ScrollRef } from "nsh";
import { Window } from "nsh/desktop";
import { Input, TextView } from "nsh/base";
import { Dict, Dictionary, type Analysis, type Article, type DictionaryInfo, type Entry, type EntryLink, type Sense } from "x-dict-native";
import { ReaderButton, ReaderSearch, ReaderSelect } from "./ui/ReaderControls";

// Rust owns the dictionaries. TSX mirrors what it returns into signals,
// because Rust state is invisible to the reactive graph.

const dictionaries = signal<DictionaryInfo[]>([]);
const loading = signal(true);
const loadError = signal<string | null>(null);
const activeDictionary = signal<string | null>(null);
const selectionDictionary = signal("source");
const savingSelectionDictionary = signal(false);
const selectionDictionaryError = signal("");

const query = signal("");
const searched = signal("");
const articles = signal<Article[]>([]);
const diagnostics = signal<string[]>([]);
const searching = signal(false);
const lookupError = signal<string | null>(null);
let lookupRevision = 0;
let readerScroll: ScrollRef | undefined;

const history = signal<string[]>([]);

/// Whether the daemon has a model configured.
const aiReady = signal(false);

/// One analysis, keyed by the sentence it explains.
type AnalysisState =
  | { status: "running" }
  | { status: "done"; analysis: Analysis }
  | { status: "failed"; message: string };
const analyses = signal<Record<string, AnalysisState>>({});

/// Whether the model settings are open.
const settingsOpen = signal(false);


function requestOpen() {
  loading.set(true);
  loadError.set(null);
  Dictionary.open()
    .then(async (opened) => {
      dictionaries.set(opened.dictionaries);
      loadError.set(opened.error);
      if (opened.error !== null) return;
      Dict.history().then((items) => history.set(items)).catch(() => {});
      Dict.model().then((model) => aiReady.set(model !== null)).catch(() => {});
      try {
        selectionDictionary.set(await Dict.selectionDictionary());
        selectionDictionaryError.set("");
      } catch {
        selectionDictionaryError.set("无法读取选词词典设置");
      }
    })
    .catch((error: unknown) => loadError.set(String(error)))
    .finally(() => loading.set(false));
}

/// Selects a dictionary, then answers the query on screen from it.
///
/// A switch is a new request, not only a new filter: the articles shown are
/// the ones the old dictionary answered, so they are asked for again.
function selectDictionary(id: string | null) {
  activeDictionary.set(id);
  const word = searched().trim();
  if (word) {
    lookup(word);
  }
}

function submit() {
  const word = query().trim();
  if (!word) return;
  lookup(word);
}

function lookup(word: string, target = word) {
  const revision = ++lookupRevision;
  closeSelectionLookup();
  const scope = activeDictionary();
  searched.set(word);
  searching.set(true);
  lookupError.set(null);
  diagnostics.set([]);
  readerScroll?.scrollTo({ y: 0, animated: false });
  Dictionary
    .lookup(target, scope)
    .then((result) => revision === lookupRevision && result.articles.length === 0 && target !== word
      ? Dictionary.lookup(word, scope)
      : result)
    .then((result) => {
      if (revision !== lookupRevision) return;
      articles.set(result.articles);
      diagnostics.set(result.diagnostics);
      history.set(result.history);
      if (loadError() !== null) requestOpen();
    })
    .catch((error: unknown) => {
      if (revision !== lookupRevision) return;
      lookupError.set(String(error));
      articles.set([]);
    })
    .finally(() => {
      if (revision === lookupRevision) searching.set(false);
    });
}

function followEntry(word: string, target = word) {
  query.set(word);
  lookup(word, target);
}

type SelectionEvent = { text: string; pageBounds?: Bounds | null };
type SelectionContext = { anchor?: Bounds | null; dictionaryId: string | null; selectedWord?: string; scope: string };
type SelectionPage = SelectionContext & { word: string; target: string } & (
  | { status: "failed" }
  | { status: "result"; id: number; articles: Article[] }
);
type SelectionLookup = SelectionContext & (
  | { status: "idle" }
  | { status: "loading"; word: string; target: string }
  | SelectionPage
);

const selectionLookup = signal<SelectionLookup | null>(null);
const selectionQuery = signal("");
const nestedSelection = signal("");
const selectionTrail = signal<{ page: SelectionPage; offset: number }[]>([]);
let selectionRevision = 0;
let selectionTimer: number | undefined;
let selectionOffset = 0;

function closeSelectionLookup() {
  clearTimeout(selectionTimer);
  selectionTimer = undefined;
  ++selectionRevision;
  selectionLookup.set(null);
  nestedSelection.set("");
  selectionTrail.set([]);
  selectionOffset = 0;
}

function openFloatingLookup() {
  closeSelectionLookup();
  selectionQuery.set("");
  selectionLookup.set({ status: "idle", dictionaryId: activeDictionary(), scope: selectionDictionary() });
}

function selectionWord(text: string) {
  const word = text.trim()
    .replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "")
    .replace(/[’‘]/g, "'");
  return word.length <= 64 && /^[\p{L}\p{M}\p{N}]+(?:[ '\-][\p{L}\p{M}\p{N}]+){0,5}$/u.test(word) ? word : "";
}

function selectLookupText(event: SelectionEvent, dictionaryId: string) {
  clearTimeout(selectionTimer);
  selectionTimer = undefined;
  const word = selectionWord(event.text);
  if (!word) return;
  const before = selectionLookup();
  if (before?.selectedWord === word && before.dictionaryId === dictionaryId) return;
  selectionTimer = setTimeout(() => {
    closeSelectionLookup();
    selectionQuery.set(word);
    lookupSelection({ dictionaryId, anchor: event.pageBounds, selectedWord: word, scope: selectionDictionary() }, word);
  }, 180);
}

function lookupSelection(context: SelectionContext, word: string, target = word) {
  const revision = ++selectionRevision;
  const dictionaryId = context.scope === "source" ? context.dictionaryId
    : context.scope === "all" ? null : context.scope.slice("dictionary:".length);
  const selection = { anchor: context.anchor, dictionaryId: context.dictionaryId, selectedWord: context.selectedWord, scope: context.scope, word, target };
  nestedSelection.set("");
  selectionOffset = 0;
  selectionLookup.set({ ...selection, status: "loading" });
  Dictionary.lookup(target, dictionaryId)
    .then((result) => revision === selectionRevision && target !== word && result.articles.length === 0
      ? Dictionary.lookup(word, dictionaryId)
      : result)
    .then((result) => {
      if (revision !== selectionRevision) return;
      selectionLookup.set({ ...selection, status: "result", id: revision, articles: result.articles });
      history.set(result.history);
    })
    .catch(() => {
      if (revision === selectionRevision) selectionLookup.set({ ...selection, status: "failed" });
    });
}

function navigateSelection(word: string, target = word) {
  const current = selectionLookup();
  if (!current) return;
  if (current.status !== "idle" && current.word === word && current.target === target && current.status !== "failed") return;
  if (current.status === "result" || (current.status === "failed" && (current.word !== word || current.target !== target))) {
    selectionTrail.update((entries) => [...entries, { page: current, offset: selectionOffset }]);
  }
  selectionQuery.set(word);
  lookupSelection(current, word, target);
}

function backSelection() {
  const entries = selectionTrail();
  const previous = entries.at(-1);
  if (!previous) return;
  ++selectionRevision;
  selectionTrail.set(entries.slice(0, -1));
  selectionOffset = previous.offset;
  nestedSelection.set("");
  selectionQuery.set(previous.page.word);
  selectionLookup.set(previous.page);
}

function openSelectionArticle(selection: SelectionLookup) {
  if (selection.status !== "result") return;
  const source = selection.articles[0]?.dictionaryId;
  if (source && activeDictionary() !== null) activeDictionary.set(source);
  followEntry(selection.word, selection.target);
}

function entryTarget(url: string) {
  const prefix = "xdict://entry?query=";
  if (!url.startsWith(prefix)) return "";
  try {
    return decodeURIComponent(url.slice(prefix.length)).trim();
  } catch {
    return "";
  }
}

function PreviewSense(props: { sense: Sense }) {
  return (
    <View class="gap-1">
      <If when={props.sense.partOfSpeech}>
        <Text class="text-xs font-semibold text-primary">{props.sense.partOfSpeech}</Text>
      </If>
      <If when={props.sense.definition}>
        <Text class="text-sm leading-5">{props.sense.definition}</Text>
      </If>
      <If when={props.sense.translation}>
        <Text class="text-sm leading-5 text-muted-foreground">{props.sense.translation}</Text>
      </If>
      <Each of={props.sense.children} key="index">
        {(child) => <View class="border-l border-border pl-2"><PreviewSense sense={child()} /></View>}
      </Each>
    </View>
  );
}

function SelectionPreview(props: { article: Article; showSource: boolean; onLookup: (word: string, target?: string) => void }) {
  const select = (event: SelectionEvent) => {
    if (event.text) nestedSelection.set(selectionWord(event.text));
  };
  const entry = () => props.article.entry;
  return (
    <View class="gap-2" selectable onSelectionChange={select}>
      <If when={props.showSource}>
        <Text class="text-xs font-medium text-muted-foreground">{props.article.dictionary}</Text>
      </If>
      <If when={entry()?.senses.length} else={
        <TextView
          html={props.article.html}
          selectable
          styles={articleStyles()}
          onSelectionChange={select}
          onLinkPress={({ url }) => {
            const target = entryTarget(url);
            if (target) props.onLookup(target);
          }}
        />
      }>
        <View class="gap-3">
          <Each of={entry()?.senses ?? []} key="index">
            {(sense) => <PreviewSense sense={sense()} />}
          </Each>
          <Each of={entry()?.sections.filter((section) => section.links.length) ?? []} key="index">
            {(section) => (
              <View class="gap-1">
                <Text class="text-xs font-semibold text-muted-foreground">
                  {sectionLabels[section().heading] ?? section().heading}
                </Text>
                <RelatedLinks items={section().links} onLookup={props.onLookup} />
              </View>
            )}
          </Each>
        </View>
      </If>
    </View>
  );
}

function SelectionPopup(props: { selection: SelectionLookup }) {
  const submit = () => {
    const word = selectionQuery().trim();
    if (word) navigateSelection(word);
  };
  return (
    <Overlay
      anchor={props.selection.anchor}
      placement="bottom"
      align="start"
      offset={6}
      margin={12}
      classList={{ "right-6 top-16": !props.selection.anchor }}
      onPressOutside={closeSelectionLookup}
      onCancel={closeSelectionLookup}
    >
      <View testID="x-dict.selection.preview" class="w-[380px] gap-3 rounded-(--radius) border border-border bg-background p-3 shadow-lg">
          <View class="flex-row items-center justify-between gap-2">
            <View class="flex-row items-center gap-2">
              <ReaderButton label="返回" accessibilityLabel="返回上一次查词" testID="x-dict.selection.back" disabled={selectionTrail().length === 0} onPress={backSelection} />
              <Text role="header" class="text-sm font-semibold">浮窗查词</Text>
            </View>
            <ReaderButton label="关闭" accessibilityLabel="关闭选词浮窗" onPress={closeSelectionLookup} />
          </View>
          <View class="flex-row items-center gap-2">
            <ReaderSearch
              testID="x-dict.selection.query"
              accessibilityLabel="浮窗单词或短语"
              autoFocus={!props.selection.selectedWord}
              value={selectionQuery()}
              onChange={(event) => selectionQuery.set(event.value)}
              onSubmit={submit}
            />
            <ReaderButton label="查询" variant="primary" testID="x-dict.selection.lookup" disabled={!selectionQuery().trim()} onPress={submit} />
          </View>
          <SelectionDictionaryControl selection={props.selection} />
          <If when={props.selection.status === "loading"}>
            <Text class="text-sm text-muted-foreground">正在查词…</Text>
          </If>
          <If when={props.selection.status === "failed"}>
            <Text class="text-sm text-muted-foreground">暂时无法查词</Text>
          </If>
          <Each of={props.selection.status === "result" ? [props.selection] : []} key={(page) => page.id}>
            {(page) => <SelectionResults page={page()} />}
          </Each>
      </View>
    </Overlay>
  );
}

function SelectionResults(props: { page: Extract<SelectionPage, { status: "result" }> }) {
  const pageId = props.page.id;
  const initialOffset = selectionOffset;
  let scroll: ScrollRef | undefined;
  let pendingRestore = initialOffset > 0;
  return (
    <If when={props.page.articles.length > 0} else={<Text class="text-sm text-muted-foreground">未找到释义</Text>}>
      <Scroll
        testID="x-dict.selection.results"
        class="max-h-56"
        contentClass="gap-4"
        ref={(node) => (scroll = node)}
        onLayout={() => {
          if (!pendingRestore || !scroll) return;
          pendingRestore = false;
          scroll.scrollTo({ y: initialOffset, animated: false });
        }}
        onScroll={({ offset }) => {
          const current = selectionLookup();
          if (current?.status === "result" && current.id === pageId) selectionOffset = offset.y;
        }}
      >
        <Each of={props.page.articles} key={(article) => `${article.dictionaryId}\u0000${article.headword}`}>
          {(article) => <SelectionPreview article={article()} showSource={!props.page.scope.startsWith("dictionary:")} onLookup={navigateSelection} />}
        </Each>
      </Scroll>
      <View class="flex-row items-center justify-between gap-2">
        <ReaderButton label="查看完整释义" onPress={() => openSelectionArticle(props.page)} />
        <If when={nestedSelection()}>
          <ReaderButton label="查选中的词" testID="x-dict.selection.follow" onPress={() => navigateSelection(nestedSelection())} />
        </If>
      </View>
    </If>
  );
}

function SelectionDictionaryControl(props: { selection: SelectionLookup }) {
  const items = () => {
    const choices = [
      { value: "source", title: "随正文词典" },
      { value: "all", title: "全部词典" },
      ...dictionaries().map((dictionary) => ({
        value: `dictionary:${dictionary.id}`,
        title: dictionary.name,
      })),
    ];
    return choices.some((item) => item.value === props.selection.scope) ? choices : [
      ...choices,
      { value: props.selection.scope, title: "已选词典暂不可用", disabled: true },
    ];
  };
  return (
    <View class="gap-1">
      <ReaderSelect
        label="浮窗查询词典"
        valueLabel={items().find((item) => item.value === props.selection.scope)?.title ?? "全部词典"}
        testID="x-dict.selection.dictionary"
        items={items()}
        value={props.selection.scope}
        disabled={loading() || loadError() !== null || savingSelectionDictionary()}
        onChange={({ value }) => {
          if (!value || value === props.selection.scope) return;
          const selection = { ...props.selection, scope: value };
          if (selection.status === "idle") {
            selectionLookup.set(selection);
          } else {
            lookupSelection(selection, selection.word, selection.target);
          }
          if (value === selectionDictionary()) return;
          savingSelectionDictionary.set(true);
          selectionDictionaryError.set("");
          Dict.saveSelectionDictionary(value)
            .then(() => selectionDictionary.set(value))
            .catch(() => selectionDictionaryError.set("保存失败，请重试"))
            .finally(() => savingSelectionDictionary.set(false));
        }}
      />
      <If when={selectionDictionaryError()}>
        <Text class="text-xs text-destructive">{selectionDictionaryError()}</Text>
      </If>
    </View>
  );
}

function SearchBar() {
  return (
    <View class="flex-row items-center gap-4 border-b border-border bg-card px-6 py-3">
      <Text class="text-lg font-semibold tracking-tight">x-dict</Text>
      <ReaderSearch
        testID="x-dict.search"
        value={query()}
        onChange={(event) => query.set(event.value)}
        onSubmit={() => submit()}
      />
      <ReaderButton label="搜索" variant="primary" testID="x-dict.search.submit" onPress={() => submit()} />
      <ReaderButton label="浮窗查词" testID="x-dict.selection.open" onPress={openFloatingLookup} />
      <ReaderButton label="模型设置…" onPress={() => settingsOpen.set(true)} />
    </View>
  );
}

/// The model settings: where the gateway is, its key, and the model to ask.
///
/// Saved into the configuration file's `[llm]` section, which the app reads on
/// the next start as well.
function ModelSettings() {
  const endpoint = signal("https://x-herald.ts.xartifact.dev/api/v1");
  const model = signal("gpt-6.2-sol");
  const key = signal("");
  const notice = signal("");
  const saving = signal(false);
  return (
    <View class="absolute inset-0 items-center justify-center bg-background/80 p-6">
      <View class="w-[520px] gap-3 rounded-(--radius) border border-border bg-card p-5">
        <Text class="text-xl font-semibold">模型设置</Text>
        <Text class="text-sm text-muted-foreground">
          AI 语法解析通过 x-herald 网关调用模型。密钥保存在配置文件里。
        </Text>
        <View class="gap-1">
          <Text class="text-sm">网关地址</Text>
          <Input class="h-9 rounded-(--radius) border border-input px-3" value={endpoint()} onChange={(e) => endpoint.set(e.value)} />
        </View>
        <View class="gap-1">
          <Text class="text-sm">虚拟密钥</Text>
          <Input class="h-9 rounded-(--radius) border border-input px-3" value={key()} placeholder="xg_…" onChange={(e) => key.set(e.value)} />
        </View>
        <View class="gap-1">
          <Text class="text-sm">模型</Text>
          <Input class="h-9 rounded-(--radius) border border-input px-3" value={model()} onChange={(e) => model.set(e.value)} />
        </View>
        <If when={notice().length > 0}>
          <Text class="text-sm text-muted-foreground">{notice()}</Text>
        </If>
        <View class="flex-row justify-end gap-2 pt-1">
          <View class="rounded-(--radius) px-3 py-1.5 active:bg-muted" role="button" onPress={() => settingsOpen.set(false)}>
            <Text>关闭</Text>
          </View>
          <ReaderButton
            label={saving() ? "正在保存…" : "保存"}
            variant="primary"
            disabled={saving()}
            onPress={() => {
              saving.set(true);
              Dict.saveAi(endpoint(), key(), model())
                .then(() => {
                  aiReady.set(true);
                  settingsOpen.set(false);
                })
                .catch((error: unknown) => notice.set(String(error)))
                .finally(() => saving.set(false));
            }}
          />
        </View>
      </View>
    </View>
  );
}

function Sidebar() {
  return (
    <View class="w-56 shrink-0 border-r border-border bg-sidebar">
      <Scroll class="flex-1" contentClass="gap-6 px-3 py-5">
        <View class="gap-1">
          <Text role="header" class="px-3 pb-2 text-sm font-semibold text-muted-foreground">词典</Text>
          <ReaderButton
            label={`全部词典 · ${dictionaries().length}`}
            variant="row"
            selected={activeDictionary() === null}
            onPress={() => selectDictionary(null)}
          />
          <Each of={dictionaries()} key={(dictionary) => dictionary.id}>
            {(dictionary) => (
              <ReaderButton
                label={dictionary().name}
                variant="row"
                selected={activeDictionary() === dictionary().id}
                onPress={() => selectDictionary(dictionary().id)}
              />
            )}
          </Each>
        </View>
        <View class="gap-1 border-t border-border pt-3">
          <View class="flex-row items-center justify-between pl-3">
            <Text role="header" class="text-sm font-semibold text-muted-foreground">最近查询</Text>
            <If when={history().length > 0}>
              <ReaderButton label="清空" onPress={() => {
                Dict.clearHistory()
                  .then(() => history.set([]))
                  .catch((error: unknown) => diagnostics.set([String(error)]));
              }} />
            </If>
          </View>
          <If when={history().length === 0}>
            <Text class="px-3 py-1 text-sm text-muted-foreground">暂无查询</Text>
          </If>
          <Each of={history()} key={(word) => word}>
            {(word) => (
              <ReaderButton
                label={word()}
                variant="row"
                onPress={() => {
                  query.set(word());
                  submit();
                }}
              />
            )}
          </Each>
        </View>
      </Scroll>
    </View>
  );
}

/** The styles every part of a dictionary article gets.
 *
 * A dictionary's own CSS never reaches the reader, so its typography is set
 * here: headings, sense numbers, examples and table cells each get a part. */
function articleStyles() {
  return {
    root: { color: token("foreground"), fontSize: 16, lineHeight: 26 },
    heading: { marginTop: 14, marginBottom: 6, fontWeight: "600" as const },
    heading1: { fontFamily: token("font-editorial"), fontWeight: "400" as const, fontSize: 44, lineHeight: 54, marginTop: 0 },
    heading2: { fontSize: 20, lineHeight: 27 },
    heading3: { fontSize: 17, lineHeight: 24 },
    paragraph: { marginTop: 3, marginBottom: 9 },
    list: { marginTop: 4, marginBottom: 4, gap: 4 },
    listItem: { gap: 4 },
    listMarker: { color: token("muted-foreground") },
    orderedList: { gap: 6 },
    link: { color: token("primary") },
    image: { marginTop: 8, marginBottom: 8, borderRadius: token("radius") },
    table: { marginTop: 10, marginBottom: 10 },
    tableGrid: { borderColor: token("border") },
    tableHead: { backgroundColor: token("muted") },
    tableHeaderCell: { padding: 8, fontWeight: "600" as const },
    tableCell: { padding: 8, borderColor: token("border") },
    strong: { fontWeight: "600" as const },
    emphasis: { fontStyle: "italic" as const },
  };
}

/// Asks the model about `word` in `sentence`, once; a second press reuses the
/// answer already held.
function analyseWrap(word: string, sentence: string) {
  const key = `${word}\u0000${sentence}`;
  const current = analyses()[key];
  if (current?.status === "running" || current?.status === "done") return;
  analyses.update((all) => ({ ...all, [key]: { status: "running" } }));
  Dict.analyse(word, sentence)
    .then((analysis) => {
      analyses.update((all) => ({ ...all, [key]: { status: "done", analysis } }));
    })
    .catch((error: unknown) => {
      analyses.update((all) => ({ ...all, [key]: { status: "failed", message: String(error) } }));
    });
}

function ExampleView(props: { english: string; chinese: string | null; word: string }) {
  const key = `${props.word}\u0000${props.english}`;
  const state = () => analyses()[key];
  return (
    <View class="gap-1">
      <Text class="text-sm leading-6 text-foreground">{props.english}</Text>
      <If when={props.chinese}>
        <Text class="text-sm leading-5 text-muted-foreground">{props.chinese}</Text>
      </If>
      <If when={aiReady()}>
        <View class="flex-row items-center gap-2">
          <ReaderButton
            label={state()?.status === "running" ? "正在解析…" : state()?.status === "done" ? "已解析" : "AI 语法解析"}
            disabled={state()?.status === "running" || state()?.status === "done"}
            busy={state()?.status === "running"}
            onPress={() => analyseWrap(props.word, props.english)}
          />
          <If when={state()?.status === "done"}>
            <Text class="text-xs text-muted-foreground">{state()?.status === "done" ? (state() as { analysis: Analysis }).analysis.model : ""}</Text>
          </If>
        </View>
      </If>
      <If when={state()?.status === "failed"}>
        <Text class="text-sm text-destructive">
          {state()?.status === "failed" ? (state() as { message: string }).message : ""}
        </Text>
      </If>
      <If when={state()?.status === "done"}>
        <View class="mt-1 rounded-(--radius) border border-border bg-card p-3">
          <TextView
            markdown={state()?.status === "done" ? (state() as { analysis: Analysis }).analysis.markdown : ""}
            selectable
            class="text-[13px]"
          />
        </View>
      </If>
    </View>
  );
}

/** One sense: its number in the margin, then its definition and examples. */
function SenseView(props: { sense: Sense; word: string }) {
  const examplesExpanded = signal(false);
  const examplePreviewCount = 2;
  const remainingExamples = () => props.sense.examples.length - examplePreviewCount;
  return (
    <View class="gap-3">
      <If when={props.sense.partOfSpeech}>
        <Text role="header" class="text-sm font-semibold text-primary">{props.sense.partOfSpeech}</Text>
      </If>
      <View class="flex-row items-start gap-3">
        <If when={props.sense.marker}>
          <Text class="w-8 shrink-0 pt-0.5 text-right text-sm font-semibold text-primary">{props.sense.marker}</Text>
        </If>
        <View class="min-w-0 flex-1 gap-3">
          <If when={props.sense.definition || props.sense.translation}>
            <View class="gap-1">
              <If when={props.sense.definition}>
                <Text class="text-base leading-6">{props.sense.definition}</Text>
              </If>
              <If when={props.sense.translation}>
                <Text class="text-base leading-6 text-muted-foreground">{props.sense.translation}</Text>
              </If>
            </View>
          </If>
          <If when={props.sense.examples.length > 0}>
            <View class="gap-2 rounded-r-(--radius) border-l-2 border-example-rule bg-card px-3 py-2">
              <Each of={props.sense.examples.slice(0, examplePreviewCount)} key="index">
                {(example) => (
                  <ExampleView english={example().english} chinese={example().chinese ?? null} word={props.word} />
                )}
              </Each>
              <If when={remainingExamples() > 0}>
                <View class="items-start">
                  <ReaderButton
                    label={examplesExpanded() ? "收起例句" : `展开 ${remainingExamples()} 个例句`}
                    selected={examplesExpanded()}
                    onPress={() => examplesExpanded.update((value) => !value)}
                  />
                </View>
              </If>
              <If when={examplesExpanded()}>
                <Each of={props.sense.examples.slice(examplePreviewCount)} key="index">
                  {(example) => (
                    <ExampleView english={example().english} chinese={example().chinese ?? null} word={props.word} />
                  )}
                </Each>
              </If>
            </View>
          </If>
          <If when={props.sense.children.length > 0}>
            <View class="gap-4 border-l border-border pl-2">
              <Each of={props.sense.children} key="index">
                {(child) => <SenseView sense={child()} word={props.word} />}
              </Each>
            </View>
          </If>
        </View>
      </View>
    </View>
  );
}

const sectionLabels: Record<string, string> = {
  Related: "相关词",
  "Related words": "相关词",
  Synonyms: "同义词",
  Antonyms: "反义词",
  "See also": "另见",
  Compare: "辨析",
  Idioms: "惯用语",
  Phrases: "短语",
  "Phrasal verbs": "短语动词",
  Derivatives: "派生词",
};

function RelatedLinks(props: { items: EntryLink[]; onLookup?: (word: string, target: string) => void }) {
  const expanded = signal(false);
  const previewCount = 8;
  return (
    <View class="gap-2">
      <View class="flex-row flex-wrap items-start gap-2">
        <Each of={props.onLookup || expanded() ? props.items : props.items.slice(0, previewCount)} key="index">
          {(link) => (
            <ReaderButton
              label={link().label}
              variant="link"
              onPress={() => (props.onLookup ?? followEntry)(link().label.replace(/\s+\(\d+\)$/, ""), link().target)}
            />
          )}
        </Each>
      </View>
      <If when={!props.onLookup && props.items.length > previewCount}>
        <View class="items-start">
          <ReaderButton
            label={expanded() ? "收起相关词" : `展开其余 ${props.items.length - previewCount} 项`}
            onPress={() => expanded.update((open) => !open)}
          />
        </View>
      </If>
    </View>
  );
}

/** A typed entry: headword, pronunciation, part of speech, senses, sections. */
function EntryView(props: { entry: Entry; dictionaryId: string }) {
  return (
    <View class="gap-6" selectable onSelectionChange={(event) => selectLookupText(event, props.dictionaryId)}>
      <View class="gap-2">
        <Text role="header" class="font-editorial text-5xl leading-tight">{props.entry.headword}</Text>
        <If when={props.entry.phonetic || props.entry.partOfSpeech}>
          <View class="flex-row flex-wrap items-baseline gap-3">
            <If when={props.entry.phonetic}>
              <Text class="text-base text-muted-foreground">/{props.entry.phonetic}/</Text>
            </If>
            <If when={props.entry.partOfSpeech}>
              <Text class="text-sm font-semibold text-primary">{props.entry.partOfSpeech}</Text>
            </If>
          </View>
        </If>
        <If when={props.entry.inflections.length > 0}>
          <Text class="text-sm leading-5 text-muted-foreground">{props.entry.inflections.join(" · ")}</Text>
        </If>
      </View>
      <If when={props.entry.senses.length > 0}>
        <View class="gap-5 border-t border-border pt-5">
          <Each of={props.entry.senses} key="index">
            {(sense) => <SenseView sense={sense()} word={props.entry.headword} />}
          </Each>
        </View>
      </If>
      <If when={props.entry.sections.length > 0}>
        <View class="gap-4 border-t border-border pt-5">
          <Each of={props.entry.sections} key="index">
            {(section) => (
              <View class="gap-3">
                <If when={section().heading}>
                  <Text role="header" class="text-sm font-semibold text-muted-foreground">
                    {sectionLabels[section().heading] ?? section().heading}
                  </Text>
                </If>
                <If
                  when={section().phrases.length > 0}
                  else={
                    <If when={section().links.length > 0} else={<Text class="text-base leading-relaxed">{section().content}</Text>}>
                      <RelatedLinks items={section().links} />
                    </If>
                  }
                >
                  <View class="gap-4">
                    <Each of={section().phrases} key="index">
                      {(phrase) => (
                        <View class="gap-2 border-t border-border pt-3">
                          <Text role="header" class="text-lg font-semibold leading-6">{phrase().title}</Text>
                          <View class="gap-3">
                            <Each of={phrase().senses} key="index">
                              {(sense) => <SenseView sense={sense()} word={phrase().title} />}
                            </Each>
                          </View>
                        </View>
                      )}
                    </Each>
                  </View>
                </If>
              </View>
            )}
          </Each>
        </View>
      </If>
    </View>
  );
}

function ArticleView(props: { article: Article }) {
  const full = signal(false);
  const collapsed = signal(false);
  const canCollapse = () => activeDictionary() === null;
  const closed = () => canCollapse() && collapsed();
  return (
    <View class="gap-3">
      <View class="min-h-8 flex-row items-center justify-between gap-3">
        <Text role="header" class="min-w-0 flex-1 text-sm font-semibold text-muted-foreground">
          {props.article.dictionary}
        </Text>
        <If when={!closed() && props.article.entry && props.article.html.trim()}>
          <ReaderButton
            label={full() ? "阅读版" : "完整词条"}
            onPress={() => {
              closeSelectionLookup();
              full.update((shown) => !shown);
            }}
          />
        </If>
        <If when={canCollapse()}>
          <ReaderButton
            label={closed() ? "展开" : "折叠"}
            accessibilityLabel={`${closed() ? "展开" : "折叠"} ${props.article.dictionary}`}
            onPress={() => {
              closeSelectionLookup();
              collapsed.update((value) => !value);
            }}
          />
        </If>
      </View>
      <If when={!closed()}>
        <If when={full() ? null : props.article.entry} else={<FullArticle article={props.article} />}>
          {(entry) => <EntryView entry={entry()} dictionaryId={props.article.dictionaryId} />}
        </If>
      </If>
    </View>
  );
}

function FullArticle(props: { article: Article }) {
  return (
    <View
      class="gap-3"
      testID="x-dict.full-article"
      selectable
      onSelectionChange={(event) => selectLookupText(event, props.article.dictionaryId)}
    >
      <If when={!props.article.html.startsWith("<h1>")}>
        <Text role="header" class="font-editorial text-5xl leading-tight">{props.article.headword}</Text>
      </If>
      <If when={props.article.html.trim()} else={<Text class="text-muted-foreground">此词条没有可显示的正文</Text>}>
        <TextView
          html={props.article.html}
          selectable
          onSelectionChange={(event) => selectLookupText(event, props.article.dictionaryId)}
          styles={articleStyles()}
          onLinkPress={({ url }) => {
            const word = entryTarget(url);
            if (word) followEntry(word);
          }}
        />
      </If>
    </View>
  );
}

function Status() {
  const headline = () => searching()
    ? "正在查询…"
    : lookupError()
      ? "查询暂时不可用"
      : loading()
        ? "正在加载词典…"
        : searched()
          ? `未找到“${searched()}”`
          : "开始查词";
  const detail = () => lookupError() ?? loadError() ?? (
    loading() || searching() ? null
      : dictionaries().length === 0 ? "当前没有可用的词典"
        : searched() ? null : "输入单词或短语，按 Enter 查询"
  );
  return (
    <View class="gap-2 py-10">
      <Text role="header" class="text-2xl font-semibold">{loadError() ? "后台服务未连接" : headline()}</Text>
      <If when={detail()}>
        <Text class="text-base text-muted-foreground">{detail()}</Text>
      </If>
      <If when={loadError() || lookupError()}>
        <View class="items-start">
          <ReaderButton label="重新连接" onPress={() => {
            lookupError.set(null);
            const word = searched().trim();
            requestOpen();
            if (word) lookup(word);
          }} />
        </View>
      </If>
    </View>
  );
}

function Content() {
  const hasResults = () => !searching() && articles().length > 0;
  return (
    <Scroll
      class="min-w-0 flex-1"
      contentClass="items-center px-8 pb-12 pt-5"
      ref={(node) => (readerScroll = node)}
      onScroll={() => {
        if (selectionTimer !== undefined || selectionLookup()?.selectedWord) closeSelectionLookup();
      }}
    >
      <View testID="x-dict.article" class="w-full max-w-[740px] gap-4">
        <If when={hasResults()} else={<Status />}>
          <Text class="text-sm text-muted-foreground">找到 {articles().length} 条释义</Text>
          <Each of={articles()} key={(article) => `${article.dictionaryId}\u0000${article.headword}`}>
            {(article) => (
              <View class="border-t border-border pb-5 pt-3">
                <ArticleView article={article()} />
              </View>
            )}
          </Each>
        </If>
        <Each of={diagnostics()} key={(line) => line}>
          {(line) => <Text class="text-sm text-muted-foreground">部分词典查询失败：{line()}</Text>}
        </Each>
      </View>
    </Scroll>
  );
}

function App() {
  requestOpen();
  return (
    <View class="flex-1 bg-background text-foreground">
      <SearchBar />
      <View class="min-h-0 flex-1 flex-row">
        <Sidebar />
        <Content />
      </View>
      <If when={settingsOpen()}>
        <ModelSettings />
      </If>
      <If when={selectionLookup()}>
        {(selection) => <SelectionPopup selection={selection()} />}
      </If>
    </View>
  );
}

mount(() => (
  <Window id="main" title="x-dict" defaultSize={{ width: 1180, height: 760 }} minSize={{ width: 680, height: 460 }}>
    {App}
  </Window>
));
