import { parseDocument } from 'htmlparser2'
import type { AnyNode, DataNode, Element } from 'domhandler'
import { memo, useMemo, type ReactNode } from 'react'
import { LruCache } from './lru'

const documentCache = new LruCache<string, AnyNode[]>(96)
const COLORS = {
  text: '#E6EAF0',
  muted: '#AAB2BF',
  accent: '#8EC5FF',
  phonetic: '#7CD4C5',
  example: '#C6D5E6',
  divider: '#FFFFFF18',
} as const

type InlineStyle = {
  bold?: boolean
  italic?: boolean
  color?: string
  fontSize?: number
}

function classify(element: Element): InlineStyle {
  const className = element.attribs.class ?? ''
  if (/phon|pr|ipa|pron/i.test(className)) return { color: COLORS.phonetic }
  if (/headword|hw|hwd|title/i.test(className)) return { color: COLORS.accent, fontSize: 26, bold: true }
  if (/example|examp|quote/i.test(className)) return { color: COLORS.example, italic: true }
  if (/pos|grammar|label|usage/i.test(className)) return { color: COLORS.muted }
  return {}
}

function textNode(node: DataNode, key: string, style: InlineStyle): ReactNode {
  const content = node.data.replace(/\s+/g, ' ')
  if (!content) return null
  return (
    <text
      key={key}
      style={{
        color: style.color ?? COLORS.text,
        fontSize: style.fontSize ?? 16,
        lineHeight: style.fontSize ? 34 : 27,
        fontWeight: style.bold ? 700 : 400,
        // GPUIX has no italic text style; color and spacing retain the distinction.
      }}
    >
      {content}
    </text>
  )
}

function inlineNodes(nodes: AnyNode[], key: string, inherited: InlineStyle = {}): ReactNode[] {
  return nodes.flatMap((node, index) => {
    const nodeKey = `${key}-${index}`
    if (node.type === 'text') return [textNode(node as DataNode, nodeKey, inherited)]
    if (node.type !== 'tag') return []

    const element = node as Element
    if (element.name === 'br') return [<text key={nodeKey} style={{ color: COLORS.text }}>{'\n'}</text>]
    const own = classify(element)
    const style = { ...inherited, ...own }
    if (element.name === 'b' || element.name === 'strong') style.bold = true
    if (element.name === 'i' || element.name === 'em') style.italic = true
    return inlineNodes(element.children, nodeKey, style)
  })
}

function blockNodes(nodes: AnyNode[], key: string): ReactNode[] {
  return nodes.flatMap((node, index) => {
    const nodeKey = `${key}-${index}`
    if (node.type === 'text') return [textNode(node as DataNode, nodeKey, {})]
    if (node.type !== 'tag') return []

    const element = node as Element
    const tag = element.name
    if (tag === 'img' || tag === 'script' || tag === 'style') return []
    if (tag === 'br') return [<div key={nodeKey} style={{ height: 8 }} />]

    if (tag === 'li') {
      return [
        <div key={nodeKey} style={{ display: 'flex', flexDirection: 'row', alignItems: 'flexStart', gap: 10, marginBottom: 7 }}>
          <text style={{ color: COLORS.accent, fontSize: 15, lineHeight: 27 }}>•</text>
          <div style={{ display: 'flex', flexDirection: 'row', flexWrap: 'wrap', flexGrow: 1, minWidth: 0 }}>
            {inlineNodes(element.children, nodeKey)}
          </div>
        </div>,
      ]
    }

    const heading = /^h[1-6]$/i.test(tag)
    const classStyle = classify(element)
    const children = inlineNodes(element.children, nodeKey, heading ? { ...classStyle, fontSize: 22, bold: true } : classStyle)
    const isBlock = heading || tag === 'div' || tag === 'p' || tag === 'section' || tag === 'article' || tag === 'ul' || tag === 'ol' || tag === 'table' || tag === 'tr'
    if (!isBlock) return [<div key={nodeKey} style={{ display: 'flex', flexDirection: 'row', flexWrap: 'wrap' }}>{children}</div>]

    return [
      <div key={nodeKey} style={{ display: 'flex', flexDirection: 'row', flexWrap: 'wrap', marginTop: heading ? 18 : 0, marginBottom: heading ? 9 : 8 }}>
        {children}
      </div>,
    ]
  })
}

const DefinitionBody = memo(function DefinitionBody({ nodes }: { nodes: AnyNode[] }) {
  return <div style={{ maxWidth: 880 }}>{blockNodes(nodes, 'definition')}</div>
})

export function Definition({ html }: { html: string }) {
  const nodes = useMemo(() => {
    const cached = documentCache.get(html)
    if (cached) return cached
    const parsed = parseDocument(html).children
    documentCache.set(html, parsed)
    return parsed
  }, [html])

  return <DefinitionBody nodes={nodes} />
}
