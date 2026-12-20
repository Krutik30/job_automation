import { Fragment, type ReactNode } from 'react'
import { slugify } from './slug'

/** Small, safe Markdown renderer for the in-app user guide: headings,
 *  paragraphs, lists (two levels), tables, code blocks, quotes, and inline
 *  `code`, **bold**, *emphasis* and [links](...). It builds React elements
 *  (no HTML injection). Guide links "NN-chapter.md#anchor" and Help Centre
 *  links "help:article-id" call `onGuideLink`;
 *  http(s) links open in a new tab; anything else renders as plain text. */

type LinkHandler = (anchor: string) => void

function inline(text: string, onGuideLink: LinkHandler, key = 'i'): ReactNode[] {
  const out: ReactNode[] = []
  const re = /`([^`]+)`|\*\*([^*]+)\*\*|\*([^*]+)\*|\[([^\]]+)\]\(([^)\s]+)\)/g
  let last = 0
  let m: RegExpExecArray | null
  let n = 0
  while ((m = re.exec(text))) {
    if (m.index > last) out.push(text.slice(last, m.index))
    const k = `${key}-${n++}`
    if (m[1] !== undefined) out.push(<code key={k}>{m[1]}</code>)
    else if (m[2] !== undefined) out.push(<strong key={k}>{inline(m[2], onGuideLink, k)}</strong>)
    else if (m[3] !== undefined) out.push(<em key={k}>{inline(m[3], onGuideLink, k)}</em>)
    else {
      const [label, target] = [m[4], m[5]]
      const guide = /^\d\d-[\w-]+\.md(?:#([\w-]+))?$/.exec(target) ?? /^help:([\w-]+)$/.exec(target)
      if (guide) {
        const anchor = guide[1] ?? ''
        out.push(<a key={k} href={`#/help/${anchor}`} onClick={(e) => { e.preventDefault(); onGuideLink(anchor) }}>{inline(label, onGuideLink, k)}</a>)
      } else if (/^https?:\/\//.test(target)) {
        out.push(<a key={k} href={target} target="_blank" rel="noopener noreferrer">{inline(label, onGuideLink, k)}</a>)
      } else {
        out.push(<Fragment key={k}>{inline(label, onGuideLink, k)}</Fragment>)
      }
    }
    last = re.lastIndex
  }
  if (last < text.length) out.push(text.slice(last))
  return out
}

const isListItem = (l: string) => /^\s*(?:[-*]|\d+\.)\s+/.test(l)
const indentOf = (l: string) => l.length - l.trimStart().length

function list(lines: string[], onGuideLink: LinkHandler, key: string): ReactNode {
  const ordered = /^\s*\d+\./.test(lines[0])
  const base = indentOf(lines[0])
  const items: { text: string; children: string[] }[] = []
  for (const line of lines) {
    if (isListItem(line) && indentOf(line) <= base) items.push({ text: line.replace(/^\s*(?:[-*]|\d+\.)\s+/, ''), children: [] })
    else if (isListItem(line)) items[items.length - 1]?.children.push(line)
    else if (items.length) {
      const last = items[items.length - 1]
      if (last.children.length) last.children[last.children.length - 1] += ` ${line.trim()}`
      else last.text += ` ${line.trim()}`
    }
  }
  const body = items.map((it, i) => <li key={i}>{inline(it.text, onGuideLink, `${key}-${i}`)}{it.children.length > 0 && list(it.children, onGuideLink, `${key}-${i}-c`)}</li>)
  return ordered ? <ol key={key}>{body}</ol> : <ul key={key}>{body}</ul>
}

export default function Markdown({ source, onGuideLink }: { source: string; onGuideLink: LinkHandler }) {
  const lines = source.replace(/\r/g, '').replace(/<!--[\s\S]*?-->/g, '').split('\n')
  const blocks: ReactNode[] = []
  let i = 0
  while (i < lines.length) {
    const line = lines[i]
    const key = `b${i}`
    if (!line.trim()) { i++; continue }
    const heading = /^(#{1,4})\s+(.*)$/.exec(line)
    if (heading) {
      const level = heading[1].length
      const text = heading[2]
      const Tag = (`h${Math.min(level + 1, 5)}`) as 'h2' | 'h3' | 'h4' | 'h5'
      blocks.push(<Tag key={key} id={`help-${slugify(text)}`}>{inline(text, onGuideLink, key)}</Tag>)
      i++
      continue
    }
    if (line.startsWith('```')) {
      const body: string[] = []
      i++
      while (i < lines.length && !lines[i].startsWith('```')) body.push(lines[i++])
      i++
      blocks.push(<pre key={key} className="help-pre">{body.join('\n')}</pre>)
      continue
    }
    if (line.trimStart().startsWith('|')) {
      const rows: string[][] = []
      while (i < lines.length && lines[i].trimStart().startsWith('|')) {
        const cells = lines[i].trim().replace(/^\||\|$/g, '').split('|').map((c) => c.trim())
        if (!cells.every((c) => /^:?-+:?$/.test(c))) rows.push(cells)
        i++
      }
      const [head, ...rest] = rows
      blocks.push(<div key={key} className="help-table"><table>
        <thead><tr>{head.map((c, j) => <th key={j} scope="col">{inline(c, onGuideLink, `${key}h${j}`)}</th>)}</tr></thead>
        <tbody>{rest.map((r, ri) => <tr key={ri}>{r.map((c, j) => <td key={j}>{inline(c, onGuideLink, `${key}r${ri}c${j}`)}</td>)}</tr>)}</tbody>
      </table></div>)
      continue
    }
    if (line.startsWith('>')) {
      const body: string[] = []
      while (i < lines.length && lines[i].startsWith('>')) body.push(lines[i++].replace(/^>\s?/, ''))
      blocks.push(<blockquote key={key} className="help-tip">{inline(body.join(' '), onGuideLink, key)}</blockquote>)
      continue
    }
    if (isListItem(line)) {
      const body: string[] = []
      while (i < lines.length && lines[i].trim() && (isListItem(lines[i]) || indentOf(lines[i]) > 0)) body.push(lines[i++])
      blocks.push(list(body, onGuideLink, key))
      continue
    }
    const para: string[] = []
    while (i < lines.length && lines[i].trim() && !/^(#{1,4}\s|```|\||>)/.test(lines[i]) && !isListItem(lines[i])) para.push(lines[i++].trim())
    blocks.push(<p key={key}>{inline(para.join(' '), onGuideLink, key)}</p>)
  }
  return <>{blocks}</>
}
