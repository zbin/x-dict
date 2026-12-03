import { execFile } from "node:child_process";
import { homedir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";

const run = promisify(execFile);

export interface Dictionary {
  id: string;
  name: string;
}

interface Example {
  english: string;
  chinese: string;
}

interface Sense {
  marker: string;
  part_of_speech?: string;
  english_definition: string;
  chinese_definition: string;
  examples: Example[];
  children: Sense[];
}

interface Section {
  heading: string;
  content: string;
  phrases?: { title: string; senses: Sense[] }[];
}

export interface Entry {
  dictionary: Dictionary;
  headword: string;
  text?: string;
  presentation?: {
    header: { headword: string; phonetic?: string; part_of_speech?: string; inflections: string[] };
    senses: Sense[];
    secondary_sections: Section[];
  };
}

export function cliPath(override?: string): string {
  const value = override?.trim();
  if (!value) return join(homedir(), ".local", "bin", "x-dict");
  if (value.startsWith("~/")) return join(homedir(), value.slice(2));
  if (!value.startsWith("/")) throw new Error("x-dict CLI 路径须为绝对路径。");
  return value;
}

async function readJson<T>(path: string, args: string[], signal?: AbortSignal): Promise<T> {
  let output: string;
  try {
    ({ stdout: output } = await run(path, ["--format", "json", ...args], {
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
      timeout: 12_000,
      signal,
    }));
  } catch (error) {
    const failure = error as NodeJS.ErrnoException & { stdout?: string; stderr?: string };
    // A miss is still a JSON report, with exit status 1 and no entries.
    if (Number(failure.code) === 1 && failure.stdout?.trim()) {
      output = failure.stdout;
    } else if (failure.code === "ENOENT") {
      throw new Error("找不到 x-dict CLI，请安装 x-dict 或检查扩展的 CLI 路径。");
    } else if (failure.stderr?.trim()) {
      throw new Error(failure.stderr.trim().split("\n")[0]);
    } else {
      throw error;
    }
  }
  return JSON.parse(output) as T;
}

export async function listDictionaries(path: string, signal?: AbortSignal): Promise<Dictionary[]> {
  const report = await readJson<{ dictionaries: Dictionary[] }>(path, ["dictionaries"], signal);
  return report.dictionaries;
}

export async function lookupWord(path: string, word: string, dictionaryId?: string, signal?: AbortSignal): Promise<Entry[]> {
  const scope = dictionaryId ? ["--dictionary", dictionaryId] : [];
  const report = await readJson<{ entries: Entry[]; diagnostics: { message: string }[] }>(
    path, [...scope, "--", word], signal,
  );
  if (!report.entries.length && report.diagnostics.length) {
    throw new Error(report.diagnostics[0].message);
  }
  return report.entries;
}
