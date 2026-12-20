import { useEffect, useMemo, useState } from 'react'
import Markdown from '../lib/Markdown'
import { slugify } from '../lib/slug'
import { useMediaQuery } from '../lib/router'
import { ARTICLES, CATEGORIES, GLOSSARY, WORKFLOW, articleById } from '../help/content.ts'
import { searchArticles, searchGlossary } from '../help/search.ts'
import type { Article, Availability } from '../help/types.ts'
import WorkflowDiagram from '../help/WorkflowDiagram'
import './Help.css'

/**
 * Help Centre (docs/frontend/HELP_CENTRE.md).
 *
 * - Articles: modular data in src/help/articles (one file per area).
 * - Full user guide: the Markdown chapters in docs/user-guide, bundled at
 *   build time (single source for GitHub and the app). Chapters marked
 *   `audience: admin` are excluded from the bundle.
 * - Routes: `#/help` (home), `#/help/<article-id>`, `#/help/glossary`,
 *   `#/help/guide` and `#/help/<guide-section-slug>` (older links).
 */
const FILES = import.meta.glob(['../../../docs/user-guide/0*.md', '!**/06-compute-nodes.md'], {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

interface Section { id: string; title: string; chapter: string; body: string }
interface Chapter { file: string; title: string; sections: Section[] }

function parseGuide(): Chapter[] {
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

const AVAILABILITY: Record<Availability, string> = {
  implemented: 'Available',
  optional: 'Optional',
  planned: 'Planned',
  external: 'Needs external setup',
}

const anchorFromHash = () => decodeURIComponent(window.location.hash.replace(/^#\/?help\/?/, '').split('?')[0])

export default function Help({ isAdmin }: { isAdmin: boolean }) {
  const guide = useMemo(parseGuide, [])
  const articles = useMemo(() => ARTICLES.filter((a) => isAdmin || !a.adminOnly), [isAdmin])
  const guideSections = useMemo(() => guide.flatMap((c) => c.sections), [guide])
  const [query, setQuery] = useState('')
  const [anchor, setAnchor] = useState(anchorFromHash)
  const wide = useMediaQuery('(min-width: 861px)')

  useEffect(() => {
    const onHash = () => { setAnchor(anchorFromHash()); setQuery('') }
    window.addEventListener('hashchange', onHash)
    return () => window.removeEventListener('hashchange', onHash)
  }, [])
  // Older links point at user-guide sections: scroll to them once rendered.
  useEffect(() => {
    if (!anchor || articleById(anchor) || anchor === 'glossary' || anchor === 'guide') return
    const t = window.setTimeout(() => document.getElementById(`help-${anchor}`)?.scrollIntoView({ block: 'start' }), 50)
    return () => window.clearTimeout(t)
  }, [anchor])

  const go = (id: string) => {
    setQuery('')
    window.history.pushState(null, '', id ? `#/help/${id}` : '#/help')
    setAnchor(id)
    window.scrollTo({ top: 0 })
    if (!articleById(id)) window.setTimeout(() => document.getElementById(`help-${id}`)?.scrollIntoView({ block: 'start' }), 50)
  }

  const q = query.trim()
  const article = articleById(anchor)
  const isGuideSection = !!anchor && guideSections.some((s) => s.id === anchor)

  return (
    <div className="page help">
      <header className="page-head help-head">
        <div>
          <h1>Help Centre</h1>
          <p className="muted">How Job Search OS works, step by step — what is available today, what is optional and what is planned.</p>
        </div>
        <label className="help-search">
          <span className="sr-only">Search help</span>
          <input type="search" placeholder="Search help, e.g. readiness, consent, backend…" value={query} onChange={(e) => setQuery(e.target.value)} />
        </label>
      </header>
      <div className="help-layout">
        <details className="help-toc" open={wide} key={wide ? 'wide' : 'narrow'}>
          <summary>Browse topics</summary>
          <nav aria-label="Help topics">
            <a className={`help-toc-home ${!anchor ? 'is-current' : ''}`} href="#/help" onClick={(e) => { e.preventDefault(); go('') }}>Help home</a>
            {CATEGORIES.map((c) => {
              const list = articles.filter((a) => a.category === c.id)
              return list.length === 0 ? null : (
                <div key={c.id} className="help-toc-chapter">
                  <p>{c.title}</p>
                  <ul>{list.map((a) => (
                    <li key={a.id}><a href={`#/help/${a.id}`} aria-current={anchor === a.id ? 'location' : undefined}
                      onClick={(e) => { e.preventDefault(); go(a.id) }}>{a.title}</a></li>
                  ))}</ul>
                </div>
              )
            })}
            <div className="help-toc-chapter">
              <p>Reference</p>
              <ul>
                <li><a href="#/help/glossary" aria-current={anchor === 'glossary' ? 'location' : undefined} onClick={(e) => { e.preventDefault(); go('glossary') }}>Glossary</a></li>
                <li><a href="#/help/guide" aria-current={anchor === 'guide' || isGuideSection ? 'location' : undefined} onClick={(e) => { e.preventDefault(); go('guide') }}>Full user guide</a></li>
              </ul>
            </div>
            {isAdmin && <p className="muted help-admin-note">Administrators: compute nodes and deployment are described in <code>docs/deployment/</code>; live checks are in System configuration → Diagnostics.</p>}
          </nav>
        </details>
        <article className="help-content">
          {q ? (
            <SearchResults query={q} articles={articles} sections={guideSections} onOpen={go} />
          ) : article ? (
            <ArticleView article={article} onOpen={go} />
          ) : anchor === 'glossary' ? (
            <Glossary onOpen={go} />
          ) : anchor === 'guide' || isGuideSection ? (
            <>
              <p className="muted">The complete user guide, chapter by chapter. It is also in the project documentation (<code>docs/user-guide</code>).</p>
              {guide.map((c) => c.sections.length === 0 ? null : (
                <section key={c.file} className="help-chapter">
                  <Markdown source={`# ${c.title}\n\n${c.sections.map((s) => s.body).join('\n')}`} onGuideLink={go} />
                </section>
              ))}
            </>
          ) : (
            <HelpHome articles={articles} onOpen={go} unknown={anchor} />
          )}
        </article>
      </div>
    </div>
  )
}

function HelpHome({ articles, onOpen, unknown }: { articles: Article[]; onOpen: (id: string) => void; unknown: string }) {
  return (
    <>
      {unknown && <div className="alert alert-error" role="status"><p>That help page does not exist. Here is the Help home.</p></div>}
      <h2>The workflow at a glance</h2>
      <WorkflowDiagram nodes={WORKFLOW} onOpen={onOpen} />
      <p className="help-key">
        <span className="help-avail help-avail-implemented">Available</span> works today ·{' '}
        <span className="help-avail help-avail-optional">Optional</span> works when configured or chosen ·{' '}
        <span className="help-avail help-avail-planned">Planned</span> not available yet ·{' '}
        <span className="help-avail help-avail-external">Needs external setup</span> requires something outside the app
      </p>
      <div className="help-cards">
        {CATEGORIES.map((c) => {
          const list = articles.filter((a) => a.category === c.id)
          return list.length === 0 ? null : (
            <section key={c.id} className="help-card">
              <h3>{c.title}</h3>
              <p className="muted small">{c.intro}</p>
              <ul>{list.map((a) => <li key={a.id}><a href={`#/help/${a.id}`} onClick={(e) => { e.preventDefault(); onOpen(a.id) }}>{a.title}</a></li>)}</ul>
            </section>
          )
        })}
      </div>
    </>
  )
}

function ArticleView({ article: a, onOpen }: { article: Article; onOpen: (id: string) => void }) {
  const category = CATEGORIES.find((c) => c.id === a.category)
  return (
    <div className="help-article">
      <p className="help-crumb"><a href="#/help" onClick={(e) => { e.preventDefault(); onOpen('') }}>Help</a> › {category?.title}</p>
      <h2 className="help-article-title">{a.title}</h2>
      <p className="help-summary">{a.summary}</p>
      <ul className="help-availability" aria-label="Availability">
        {a.availability.map((x, i) => (
          <li key={i}><span className={`help-avail help-avail-${x.kind}`}>{AVAILABILITY[x.kind]}</span> {x.text}</li>
        ))}
      </ul>
      <Markdown source={a.body} onGuideLink={onOpen} />

      {a.steps && a.steps.length > 0 && (
        <section className="help-block">
          <h3>Step by step</h3>
          <ol className="help-steps">
            {a.steps.map((s, i) => (
              <li key={i}>
                <strong>{s.title}</strong>
                <p>{s.detail}</p>
                {s.screen && <a className="small" href={`#/${s.screen}`}>Go there →</a>}
              </li>
            ))}
          </ol>
        </section>
      )}

      {a.troubleshooting && a.troubleshooting.length > 0 && (
        <section className="help-block">
          <h3>Troubleshooting</h3>
          {a.troubleshooting.map((t, i) => (
            <details key={i} className="help-expand">
              <summary>{t.symptom}</summary>
              <dl>
                <dt>Likely cause</dt><dd>{t.cause}</dd>
                <dt>What to do</dt><dd>{t.solution}</dd>
              </dl>
            </details>
          ))}
        </section>
      )}

      {a.faqs && a.faqs.length > 0 && (
        <section className="help-block">
          <h3>Frequently asked questions</h3>
          {a.faqs.map((f, i) => (
            <details key={i} className="help-expand">
              <summary>{f.q}</summary>
              <p>{f.a}</p>
            </details>
          ))}
        </section>
      )}

      {a.related.length > 0 && (
        <section className="help-block">
          <h3>Related articles</h3>
          <ul className="help-related">
            {a.related.map((id) => {
              const r = articleById(id)
              return r ? <li key={id}><a href={`#/help/${id}`} onClick={(e) => { e.preventDefault(); onOpen(id) }}>{r.title}</a> <span className="muted small">— {r.summary}</span></li> : null
            })}
          </ul>
        </section>
      )}
    </div>
  )
}

function Glossary({ onOpen }: { onOpen: (id: string) => void }) {
  const sorted = [...GLOSSARY].sort((a, b) => a.term.localeCompare(b.term))
  return (
    <>
      <h2>Glossary</h2>
      <dl className="help-glossary">
        {sorted.map((g) => (
          <div key={g.term} id={`help-${slugify(g.term)}`}>
            <dt>{g.term}</dt>
            <dd>{g.definition}{g.article && <> <a href={`#/help/${g.article}`} onClick={(e) => { e.preventDefault(); onOpen(g.article!) }}>More</a></>}</dd>
          </div>
        ))}
      </dl>
    </>
  )
}

function SearchResults({ query, articles, sections, onOpen }: { query: string; articles: Article[]; sections: Section[]; onOpen: (id: string) => void }) {
  const hits = searchArticles(articles, query)
  const terms = searchGlossary(GLOSSARY, query)
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  const guideHits = sections.filter((s) => words.every((w) => s.body.toLowerCase().includes(w))).slice(0, 8)
  const total = hits.length + terms.length + guideHits.length
  return (
    <section aria-live="polite">
      <h2>{total} result{total === 1 ? '' : 's'} for “{query}”</h2>
      {total === 0 && <p className="muted">Try another word, or browse the topics.</p>}
      {hits.length > 0 && (
        <ul className="help-results">{hits.map((h) => (
          <li key={h.article.id}>
            <a href={`#/help/${h.article.id}`} onClick={(e) => { e.preventDefault(); onOpen(h.article.id) }}>{h.article.title}</a>
            <span className="muted small"> — {CATEGORIES.find((c) => c.id === h.article.category)?.title}</span>
            <p className="small">{h.snippet}</p>
          </li>
        ))}</ul>
      )}
      {terms.length > 0 && (
        <>
          <h3>Glossary</h3>
          <dl className="help-glossary">{terms.map((g) => <div key={g.term}><dt>{g.term}</dt><dd>{g.definition}</dd></div>)}</dl>
        </>
      )}
      {guideHits.length > 0 && (
        <>
          <h3>In the full user guide</h3>
          <ul className="help-results">{guideHits.map((s) => (
            <li key={s.id}><a href={`#/help/${s.id}`} onClick={(e) => { e.preventDefault(); onOpen(s.id) }}>{s.title}</a><span className="muted small"> — {s.chapter}</span></li>
          ))}</ul>
        </>
      )}
    </section>
  )
}
