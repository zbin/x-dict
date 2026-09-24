import { useEffect, useMemo, useState } from 'react'
import { render } from '@gpuix/react'
import { Definition } from './definition'
import { DictionaryService, type DictionaryMatch, type LookupResult } from './dictionary'

const service = new DictionaryService()
const dictionaries = service.list()
const COLORS = {
  background: '#171717',
  panel: '#202020',
  border: '#343434',
  text: '#ECECEC',
  muted: '#9B9B9B',
  accent: '#75BFFF',
} as const

function App() {
  const [query, setQuery] = useState('hello')
  const [results, setResults] = useState<LookupResult[]>([])
  const [suggestions, setSuggestions] = useState<DictionaryMatch[]>([])
  const [selected, setSelected] = useState(0)
  const [error, setError] = useState<string | null>(null)

  const active = results[selected] ?? null
  const resultLabel = useMemo(() => active ? `${active.word} · ${active.dictionary.name}` : '输入单词后按 Enter 查询', [active])

  const search = (term: string) => {
    try {
      const found = service.lookup(term)
      setResults(found)
      setSelected(0)
      setSuggestions(service.suggest(term, 16))
      setError(found.length === 0 ? `没有在 ${dictionaries.length} 部词典中找到 “${term}”` : null)
    } catch (reason) {
      setResults([])
      setError(reason instanceof Error ? reason.message : String(reason))
    }
  }

  useEffect(() => {
    search(query)
    return () => service.close()
  }, [])

  return (
    <div style={{ height: '100%', display: 'flex', flexDirection: 'row', backgroundColor: COLORS.background }}>
      <div style={{ width: 272, flexShrink: 0, padding: 18, borderRightWidth: 1, borderColor: COLORS.border, backgroundColor: COLORS.panel }}>
        <text style={{ color: COLORS.text, fontSize: 20, fontFamily: 'DejaVu Sans' }}>x-dict</text>
        <text style={{ color: COLORS.muted, fontSize: 12, marginTop: 4, marginBottom: 18 }}>{`${dictionaries.length} 部本地 MDict 词典`}</text>
        <input
          testId="search"
          autoFocus
          value={query}
          placeholder="输入英文单词"
          onChange={(event) => setQuery(event.value ?? '')}
          onSubmit={() => search(query)}
          theme={{ bg: '#2A2A2A', text: COLORS.text, textMuted: COLORS.muted, border: COLORS.border, accent: COLORS.accent, caret: COLORS.accent }}
          style={{ height: 40, paddingLeft: 11, paddingRight: 11, borderRadius: 8, marginBottom: 16, fontSize: 15, lineHeight: 22 }}
        />
        <text style={{ color: COLORS.muted, fontSize: 12, marginBottom: 8 }}>候选词</text>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
          {suggestions.map((match, index) => (
            <div
              key={`${match.dictionary.id}-${match.word}`}
              onClick={() => { setQuery(match.word); search(match.word) }}
              style={{ paddingTop: 8, paddingBottom: 8, paddingLeft: 9, paddingRight: 9, borderRadius: 6, cursor: 'pointer', hover: { backgroundColor: '#303030' } }}
            >
              <text style={{ color: COLORS.text, fontSize: 14 }}>{match.word}</text>
              {index === 0 ? <text style={{ color: COLORS.muted, fontSize: 11, marginTop: 3 }}>{match.dictionary.name}</text> : null}
            </div>
          ))}
        </div>
      </div>
      <div style={{ flexGrow: 1, minWidth: 0, overflowY: 'scroll' }}>
        <div style={{ width: '100%', maxWidth: 960, paddingTop: 34, paddingBottom: 54, paddingLeft: 46, paddingRight: 46 }}>
          <text style={{ color: COLORS.accent, fontSize: 28, lineHeight: 36, marginBottom: 8 }}>{resultLabel}</text>
          {error ? <text style={{ color: COLORS.muted, fontSize: 16 }}>{error}</text> : null}
          {results.length > 1 ? (
            <div style={{ display: 'flex', flexDirection: 'row', flexWrap: 'wrap', gap: 8, marginTop: 12, marginBottom: 22 }}>
              {results.map((result, index) => (
                <div key={result.dictionary.id} onClick={() => setSelected(index)} style={{ cursor: 'pointer', paddingTop: 7, paddingBottom: 7, paddingLeft: 10, paddingRight: 10, borderRadius: 6, backgroundColor: index === selected ? '#25435A' : '#2A2A2A' }}>
                  <text style={{ color: index === selected ? COLORS.accent : COLORS.muted, fontSize: 12 }}>{result.dictionary.name}</text>
                </div>
              ))}
            </div>
          ) : null}
          {active ? <Definition html={active.definition} /> : null}
        </div>
      </div>
    </div>
  )
}

render(<App />, { title: 'x-dict', width: 1180, height: 760 })
