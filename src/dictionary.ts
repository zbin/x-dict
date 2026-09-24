import { existsSync, readdirSync } from 'node:fs'
import { basename, dirname, extname, join, resolve } from 'node:path'
import { MDX, type MDD } from 'js-mdict'
import { LruCache } from './lru'

type MdictRecord = { keyText: string; definition: string | null }
type MdictKey = { keyText: string }

type MDXReader = InstanceType<typeof MDX>
type MDDReader = MDD

export type DictionarySource = {
  id: string
  name: string
  path: string
}

export type LookupResult = {
  dictionary: DictionarySource
  word: string
  definition: string
}

export type DictionaryMatch = {
  dictionary: DictionarySource
  word: string
}

type OpenDictionary = {
  source: DictionarySource
  reader: MDXReader
  resources: MDDReader[]
}

const DEFAULT_DIRECTORY = join(process.env.HOME ?? '', 'Documents', 'dict')
const LINK_PREFIX = '@@@LINK='

function dictionaryId(path: string): string {
  return path.normalize('NFC')
}

function titleFromPath(path: string): string {
  return basename(path, extname(path))
}

function findMddFiles(mdxPath: string): string[] {
  const directory = dirname(mdxPath)
  const stem = basename(mdxPath, '.mdx')
  const escapedStem = stem.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  const pattern = new RegExp(`^${escapedStem}(?:\\.\\d+)?\\.mdd$`, 'iu')

  return readdirSync(directory)
    .filter((entry) => pattern.test(entry))
    .sort((left, right) => {
      const leftPart = left.slice(`${stem}.mdd`.length)
      const rightPart = right.slice(`${stem}.mdd`.length)
      return leftPart.localeCompare(rightPart, undefined, { numeric: true })
    })
    .map((entry) => join(directory, entry))
}

function normalizeLink(definition: string): string | null {
  const link = definition.trim()
  return link.startsWith(LINK_PREFIX) ? link.slice(LINK_PREFIX.length).trim() : null
}

export function discoverDictionaries(directory = DEFAULT_DIRECTORY): DictionarySource[] {
  const root = resolve(directory)
  if (!existsSync(root)) return []

  const sources: DictionarySource[] = []
  for (const entry of readdirSync(root, { withFileTypes: true })) {
    const path = join(root, entry.name)
    if (entry.isFile() && extname(entry.name).toLowerCase() === '.mdx') {
      sources.push({ id: dictionaryId(path), name: titleFromPath(path), path })
    }
    if (!entry.isDirectory()) continue
    for (const child of readdirSync(path, { withFileTypes: true })) {
      if (!child.isFile() || extname(child.name).toLowerCase() !== '.mdx') continue
      const mdxPath = join(path, child.name)
      sources.push({ id: dictionaryId(mdxPath), name: titleFromPath(mdxPath), path: mdxPath })
    }
  }

  return sources.sort((left, right) => left.name.localeCompare(right.name, 'zh-Hans-CN'))
}

export class DictionaryService {
  private readonly open = new Map<string, OpenDictionary>()
  private readonly lookupCache = new LruCache<string, LookupResult[]>(256)
  private readonly suggestionCache = new LruCache<string, DictionaryMatch[]>(128)

  constructor(readonly directory = DEFAULT_DIRECTORY) {}

  list(): DictionarySource[] {
    return discoverDictionaries(this.directory)
  }

  private openDictionary(source: DictionarySource): OpenDictionary {
    const existing = this.open.get(source.id)
    if (existing) return existing

    const opened: OpenDictionary = {
      source,
      reader: new MDX(source.path),
      resources: findMddFiles(source.path).map((path) => new (requireMdd())(path)),
    }
    this.open.set(source.id, opened)
    return opened
  }

  lookup(word: string, sourceIds?: readonly string[]): LookupResult[] {
    const term = word.trim()
    if (!term) return []

    const cacheKey = `${sourceIds?.join('\u0000') ?? '*'}\u0001${term.toLocaleLowerCase()}`
    const cached = this.lookupCache.get(cacheKey)
    if (cached) return cached

    const sources = this.list().filter((source) => !sourceIds || sourceIds.includes(source.id))
    const results = sources.flatMap((source) => {
      const dictionary = this.openDictionary(source)
      const resolved = this.resolveRecord(dictionary, term)
      if (!resolved || !resolved.definition) return []
      return [{ dictionary: source, word: resolved.keyText, definition: resolved.definition }]
    })
    this.lookupCache.set(cacheKey, results)
    return results
  }

  suggest(prefix: string, limit = 30, sourceIds?: readonly string[]): DictionaryMatch[] {
    const term = prefix.trim()
    if (!term) return []

    const cacheKey = `${sourceIds?.join('\u0000') ?? '*'}\u0001${limit}\u0001${term.toLocaleLowerCase()}`
    const cached = this.suggestionCache.get(cacheKey)
    if (cached) return cached

    const sources = this.list().filter((source) => !sourceIds || sourceIds.includes(source.id))
    const matches: DictionaryMatch[] = []
    const seen = new Set<string>()
    for (const source of sources) {
      const reader = this.openDictionary(source).reader
      for (const key of reader.prefix(term) as MdictKey[]) {
        const value = key.keyText.trim()
        const signature = value.toLocaleLowerCase()
        if (!value || seen.has(signature)) continue
        seen.add(signature)
        matches.push({ dictionary: source, word: value })
        if (matches.length === limit) {
          this.suggestionCache.set(cacheKey, matches)
          return matches
        }
      }
    }
    this.suggestionCache.set(cacheKey, matches)
    return matches
  }

  resolveResource(source: DictionarySource, key: string): string | null {
    const dictionary = this.openDictionary(source)
    for (const resource of dictionary.resources) {
      const match = resource.locate(key) as MdictRecord
      if (match.definition) return match.definition
    }
    return null
  }

  close(): void {
    for (const dictionary of this.open.values()) {
      dictionary.reader.close()
      for (const resource of dictionary.resources) resource.close()
    }
    this.open.clear()
    this.lookupCache.clear()
    this.suggestionCache.clear()
  }

  private resolveRecord(dictionary: OpenDictionary, word: string): MdictRecord | null {
    const visited = new Set<string>()
    let current = word
    for (let hops = 0; hops < 8; hops += 1) {
      const normalized = current.toLocaleLowerCase()
      if (visited.has(normalized)) return null
      visited.add(normalized)

      const record = dictionary.reader.lookup(current) as MdictRecord
      if (!record.definition) return null
      const target = normalizeLink(record.definition)
      if (!target) return record
      current = target
    }
    return null
  }
}

function requireMdd(): typeof MDD {
  // js-mdict exposes MDD at runtime but its historic declaration is incomplete.
  return (require('js-mdict') as { MDD: typeof MDD }).MDD
}
