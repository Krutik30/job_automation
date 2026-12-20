import { useState, type FormEvent } from 'react'
import { semanticSearch, type SemanticResults } from '../api/system'
import HelpLink from '../help/HelpLink'
import { Notice } from './ui/Feedback'

const TYPE_LABEL: Record<string, string> = { job: 'Job', contribution: 'Contribution', project: 'Project' }

/** Search your own records by meaning when vectors are available, by words
 *  otherwise. Results are retrieval hints, never proof of a skill. */
export default function SemanticSearch({ types, placeholder, scope }: { types: Array<'job' | 'contribution' | 'project'>; placeholder: string; scope?: string }) {
  const [q, setQ] = useState('')
  const [res, setRes] = useState<SemanticResults | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  async function submit(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError('')
    try {
      setRes(await semanticSearch(q, types, scope))
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Search failed')
    } finally {
      setBusy(false)
    }
  }
  return (
    <section className="semantic-search">
      <form className="row" onSubmit={submit}>
        <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={placeholder} aria-label="Search by meaning" minLength={3} maxLength={300} />
        <button className="btn btn-secondary btn-sm" disabled={busy || q.trim().length < 3}>{busy ? 'Searching…' : 'Search'}</button>
        <HelpLink article="semantic-search" />
      </form>
      {error && <Notice kind="error">{error}</Notice>}
      {res && (
        <div className="semantic-results">
          <p className="muted small">{res.mode === 'semantic' ? 'Ranked by meaning.' : 'Word search.'} {res.reason}</p>
          {res.items.length === 0 ? <p className="muted small">Nothing found.</p> : (
            <ul>{res.items.map((i) => (
              <li key={`${i.entity_type}-${i.id}`}>
                <span className="tag">{TYPE_LABEL[i.entity_type] ?? i.entity_type}</span> <strong>{i.title}</strong>
                <div className="small">{i.snippet}</div>
                <div className="muted small">{i.why}</div>
              </li>
            ))}</ul>
          )}
        </div>
      )}
    </section>
  )
}
