import { useEffect, useMemo, useState } from 'react'
import Markdown from '../lib/Markdown'
import { slugify } from '../lib/slug'
import './Help.css'

/** Help & User Guide. The chapters are the Markdown files in
 *  docs/user-guide (single source for GitHub and the app), bundled at build
 *  time. Chapters marked `audience: admin` are excluded from the bundle so
 *  administrative procedures never ship to every browser. */
const FILES = import.meta.glob(['../../../docs/user-guide/0*.md', '!**/06-compute-nodes.md'], {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

interface Section { id: string; title: string; chapter: string; body: string }
interface Chapter { file: string; title: string; sections: Section[] }

function parse(): Chapter[] {
  return Object.entries(FILES)
    .filter(([, src]) => !/<!--\s*audience:\s*admin\s*-->/.test(src))
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([path, src]) => {
      const text = src.replace(/\r/g, '').replace(/<!--[\s\S]*?-->/g, '')
      const title = /^#\s+(.+)$/m.exec(text)?.[1] ?? path
      const parts = text.split(/^(?=##\s)/m).filter((p) => p.startsWith('## '))
      const sections = parts.map((p) => {
        const heading = p.slice(3, p.indexOf('\n') === -1 ? undefined : p.indexOf('\n')).trim()
        return { id: slugify(heading), title: heading, chapter: title, body: p }
      })
      return { file: path.split('/').pop() ?? path, title, sections }
    })
}

const anchorFromHash = () => decodeURIComponent(window.location.hash.replace(/^#\/?help\/?/, ''))

export default function Help({ isAdmin }: { isAdmin: boolean }) {
  const chapters = useMemo(parse, [])
  const [query, setQuery] = useState('')
  const [anchor, setAnchor] = useState(anchorFromHash)

  useEffect(() => {
    const onHash = () => setAnchor(anchorFromHash())
    window.addEventListener('hashchange', onHash)
    return () => window.removeEventListener('hashchange', onHash)
  }, [])
  useEffect(() => {
    if (!anchor) return
    // After the router scrolled to the top, bring the section into view.
    const t = window.setTimeout(() => document.getElementById(`help-${anchor}`)?.scrollIntoView({ block: 'start' }), 50)
    return () => window.clearTimeout(t)
  }, [anchor])

  const go = (id: string) => {
    setQuery('')
    window.history.replaceState(null, '', `#/help/${id}`)
    setAnchor(id)
    document.getElementById(`help-${id}`)?.scrollIntoView({ block: 'start' })
  }

  const q = query.trim().toLowerCase()
  const matches = q
    ? chapters.flatMap((c) => c.sections).filter((s) => s.title.toLowerCase().includes(q) || s.body.toLowerCase().includes(q))
    : []

  return (
    <div className="page help">
      <header className="page-head">
        <div>
          <h1>Help &amp; User Guide</h1>
          <p className="muted">How to use Job Search OS, step by step.</p>
        </div>
      </header>
      <div className="help-layout">
        <nav className="help-toc" aria-label="User guide contents">
          <label className="help-search">
            <span className="sr-only">Search the guide</span>
            <input type="search" placeholder="Search the guide…" value={query} onChange={(e) => setQuery(e.target.value)} />
          </label>
          {chapters.map((c) => (
            <div key={c.file} className="help-toc-chapter">
              <p>{c.title}</p>
              <ul>{c.sections.map((s) => (
                <li key={s.id}><a href={`#/help/${s.id}`} aria-current={anchor === s.id ? 'location' : undefined}
                  onClick={(e) => { e.preventDefault(); go(s.id) }}>{s.title}</a></li>
              ))}</ul>
            </div>
          ))}
          {isAdmin && <p className="muted help-admin-note">Administrators: connecting compute nodes and worker status are described in
            the project documentation (<code>docs/user-guide/06-compute-nodes.md</code> and <code>deployment/compute-node/</code>) and on the Operations page.</p>}
        </nav>
        <article className="help-content">
          {q ? (
            <section aria-live="polite">
              <h2>{matches.length} result{matches.length === 1 ? '' : 's'} for “{query.trim()}”</h2>
              {matches.length === 0 && <p className="muted">Try another word, or browse the contents.</p>}
              <ul className="help-results">{matches.map((s) => (
                <li key={s.id}><a href={`#/help/${s.id}`} onClick={(e) => { e.preventDefault(); go(s.id) }}>{s.title}</a>
                  <span className="muted"> — {s.chapter}</span></li>
              ))}</ul>
            </section>
          ) : chapters.map((c) => (
            <section key={c.file} className="help-chapter">
              {c.sections.length === 0 ? null : <Markdown source={`# ${c.title}\n\n${c.sections.map((s) => s.body).join('\n')}`} onGuideLink={go} />}
            </section>
          ))}
        </article>
      </div>
    </div>
  )
}
