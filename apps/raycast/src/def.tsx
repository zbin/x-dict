import {
  Action, ActionPanel, getPreferenceValues, Icon, List, LocalStorage, showToast, Toast,
  type LaunchProps,
} from "@raycast/api";
import { useEffect, useState } from "react";
import { cliPath, listDictionaries, lookupWord, type Dictionary, type Entry } from "./cli";
import { previewMarkdown } from "./preview";

const ALL = "all";
const SCOPE_KEY = "dictionary-scope";

interface Result {
  key: string;
  entries: Entry[];
  error?: string;
}

export default function Def({ arguments: { word: initialWord } }: LaunchProps<{ arguments: { word?: string } }>) {
  const { cliPath: configuredPath } = getPreferenceValues<{ cliPath?: string }>();
  const [input, setInput] = useState(initialWord ?? "");
  const [dictionaries, setDictionaries] = useState<Dictionary[]>();
  const [scope, setScope] = useState(ALL);
  const [catalogError, setCatalogError] = useState<string>();
  const [result, setResult] = useState<Result>();
  const [retry, setRetry] = useState(0);
  const word = input.trim();
  const key = JSON.stringify([word, scope, retry]);

  useEffect(() => {
    const request = new AbortController();
    setDictionaries(undefined);
    setCatalogError(undefined);
    Promise.resolve()
      .then(() => Promise.all([
        listDictionaries(cliPath(configuredPath), request.signal),
        LocalStorage.getItem<string>(SCOPE_KEY).catch(() => undefined),
      ]))
      .then(([items, saved]) => {
        if (request.signal.aborted) return;
        setScope(items.find((dictionary) => dictionary.id === saved)?.id ?? ALL);
        setDictionaries(items);
      })
      .catch((error: unknown) => {
        if (!request.signal.aborted) setCatalogError(String(error));
      });
    return () => request.abort();
  }, [configuredPath, retry]);

  useEffect(() => {
    if (!dictionaries?.length || !word) return;
    const request = new AbortController();
    const timer = setTimeout(() => {
      Promise.resolve()
        .then(() => lookupWord(cliPath(configuredPath), word, scope === ALL ? undefined : scope, request.signal))
        .then((entries) => {
          if (!request.signal.aborted) setResult({ key, entries });
        })
        .catch((error: unknown) => {
          if (!request.signal.aborted) setResult({ key, entries: [], error: String(error) });
        });
    }, 140);
    return () => {
      clearTimeout(timer);
      request.abort();
    };
  }, [configuredPath, dictionaries, key, scope, word]);

  const current = result?.key === key && dictionaries !== undefined ? result : undefined;
  const entries = current?.entries ?? [];
  const error = catalogError ?? current?.error;
  const loading = !error && (dictionaries === undefined || (dictionaries.length > 0 && !!word && !current));

  return (
    <List
      navigationTitle="x-dict"
      searchText={input}
      onSearchTextChange={setInput}
      searchBarPlaceholder={word ? `当前词条 · ${word}` : "输入单词或短语"}
      filtering={false}
      isLoading={loading}
      isShowingDetail={entries.length > 0}
      searchBarAccessory={
        <List.Dropdown
          tooltip="查询词典"
          value={scope}
          onChange={(value) => {
            setScope(value);
            void LocalStorage.setItem(SCOPE_KEY, value).catch(() =>
              showToast({ style: Toast.Style.Failure, title: "未能记住所选词典" }),
            );
          }}
        >
          <List.Dropdown.Item title="全部词典" value={ALL} />
          {dictionaries?.map((dictionary) => (
            <List.Dropdown.Item key={dictionary.id} title={dictionary.name} value={dictionary.id} />
          ))}
        </List.Dropdown>
      }
    >
      {!loading && entries.length === 0 && (
        <List.EmptyView
          icon={Icon.Book}
          title={error ? "查词失败" : dictionaries?.length === 0 ? "后台尚未加载词典" : word ? "未找到释义" : "输入单词或短语"}
          description={error ?? (word && dictionaries?.length ? word : undefined)}
          actions={error ? <ActionPanel><Action title="重试" onAction={() => setRetry((count) => count + 1)} /></ActionPanel> : undefined}
        />
      )}
      {entries.map((entry) => {
        const markdown = previewMarkdown(entry);
        return (
          <List.Item
            key={entry.dictionary.id}
            id={entry.dictionary.id}
            title={entry.dictionary.name}
            icon={Icon.Book}
            detail={<List.Item.Detail markdown={markdown} />}
            actions={
              <ActionPanel>
                <Action.CopyToClipboard title="复制词条" content={entry.text || markdown} />
                <Action.CopyToClipboard title="复制单词" content={entry.headword} />
              </ActionPanel>
            }
          />
        );
      })}
    </List>
  );
}
