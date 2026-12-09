import { useEffect, useState, type FormEvent } from 'react'
import { getSourceCatalog, importBoard, setSourceEnabled, type CatalogSource, type ImportBoardResult } from '../api/sources'
import './SourceManagement.css'

const INTEGRATION_LABEL: Record<string, string> = {
  integrated: 'Integrated',
  partner_only: 'Partner-only',
  manual_link: 'Manual link only',
}
const KIND_LABEL: Record<string, string> = { feed: 'Search feed', company_board: 'Company careers board', job_site: 'Job site' }
const REGION_LABEL: Record<string, string> = { global_remote: 'Global · remote', global: 'Global', india: 'India' }
const readable = (s: string) => s.replaceAll('_', ' ')
const when = (d?: string | null) => (d ? new Date(d).toLocaleString() : 'never')

/** Location presets for board imports (matched with Indian city aliases by the backend). */
const LOCATIONS = ['', 'India', 'Remote', 'Bengaluru', 'Chennai', 'Hyderabad', 'Pune', 'Mumbai', 'Delhi NCR', 'Noida', 'Gurugram', 'Ahmedabad']

interface Props {
  /** Called after an import adds or updates jobs. */
  onJobsChanged?: () => void
}

/** Source Management: integrated sources (enable/disable, sync health),
 *  company-board import, and evaluated sites without a permitted API. */
export default function SourceManagement({ onJobsChanged }: Props) {
  const [sources, setSources] = useState<CatalogSource[]>([])
  const [error, setError] = useState('')
  const [busy, setBusy] = useState('')
  const [filter, setFilter] = useState<'all' | 'integrated' | 'india'>('all')

  async function load() {
    try {
      setSources(await getSourceCatalog())
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load sources')
    }
  }
  useEffect(() => {
    let active = true
    getSourceCatalog()
      .then((list) => active && setSources(list))
      .catch((e) => active && setError(e instanceof Error ? e.message : 'Could not load sources'))
    return () => {
      active = false
    }
  }, [])

  async function toggle(source: CatalogSource) {
    setBusy(source.id)
    try {
      const updated = await setSourceEnabled(source.id, !source.enabled)
      setSources((list) => list.map((s) => (s.id === updated.id ? updated : s)))
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not update the source')
    } finally {
      setBusy('')
    }
  }

  const shown = sources.filter((s) => filter === 'all' || (filter === 'integrated' ? s.integration === 'integrated' : s.region === 'india'))
  const integrated = shown.filter((s) => s.integration === 'integrated')
  const others = shown.filter((s) => s.integration !== 'integrated')
  const boards = sources.filter((s) => s.kind === 'company_board' && s.integration === 'integrated')

  return (
    <section className="sources-area" id="sources">
      <div className="sources-head">
        <div>
          <p className="eyebrow">DISCOVERY SOURCES</p>
          <h1>Source Management</h1>
          <p className="subtitle">Which job sources are connected, how healthy they are, and which sites can only be opened manually.</p>
        </div>
        <div className="sources-filter" role="group" aria-label="Show sources">
          {(['all', 'integrated', 'india'] as const).map((f) => (
            <button key={f} className={filter === f ? 'active' : ''} onClick={() => setFilter(f)}>
              {f === 'all' ? 'All' : f === 'integrated' ? 'Integrated' : 'India'}
            </button>
          ))}
        </div>
      </div>
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}

      <BoardImport boards={boards} onImported={() => { void load(); onJobsChanged?.() }} />

      {integrated.length > 0 && <h2 className="sources-section">Integrated</h2>}
      <div className="sources-grid">
        {integrated.map((s) => (
          <article key={s.id} className={`source-card ${s.enabled ? '' : 'is-disabled'}`}>
            <header>
              <div>
                <h3>{s.name}</h3>
                <p className="source-sub">{KIND_LABEL[s.kind]} · {REGION_LABEL[s.region] ?? s.region}</p>
              </div>
              <label className="source-switch">
                <input type="checkbox" checked={s.enabled} disabled={busy === s.id} onChange={() => void toggle(s)} />
                <span>{s.enabled ? 'Enabled' : 'Disabled'}</span>
              </label>
            </header>
            <SyncLine source={s} />
            <p className="source-note">{s.access_note}</p>
            <Chips title="Source-side filters" items={s.source_filters} empty="None — everything is filtered locally" />
            <Chips title="Applied locally after fetching" items={s.filters_applied_locally} />
            <Limits items={s.limitations} />
            {s.reference_url && <a href={s.reference_url} target="_blank" rel="noreferrer">API documentation ↗</a>}
          </article>
        ))}
      </div>

      {others.length > 0 && (
        <>
          <h2 className="sources-section">Not integrated (no permitted access)</h2>
          <p className="sources-muted">
            These sites have no public API or permitted feed for job seekers, or offer APIs only to partners. The app does not scrape them.
            Open the site, then add a job with “Import from a job URL” (where the page is publicly accessible) or manually.
          </p>
          <div className="sources-grid">
            {others.map((s) => (
              <article key={s.id} className="source-card is-unavailable">
                <header>
                  <div>
                    <h3>{s.name}</h3>
                    <p className="source-sub">{REGION_LABEL[s.region] ?? s.region}</p>
                  </div>
                  <span className={`source-badge b-${s.integration}`}>{INTEGRATION_LABEL[s.integration]}</span>
                </header>
                <p className="source-note">{s.access_note}</p>
                <Limits items={s.limitations} />
                <div className="source-links">
                  <a href={s.homepage} target="_blank" rel="noreferrer">Open {s.name} ↗</a>
                  {s.reference_url && <a href={s.reference_url} target="_blank" rel="noreferrer">Terms / docs ↗</a>}
                </div>
              </article>
            ))}
          </div>
        </>
      )}
    </section>
  )
}

function SyncLine({ source }: { source: CatalogSource }) {
  const s = source.sync
  if (!s?.last_attempt_at) return <p className="source-sync">Not synced yet</p>
  const failing = (s.consecutive_failures ?? 0) > 0
  return (
    <p className={`source-sync ${failing ? 'is-failing' : 'is-ok'}`}>
      Last success: {when(s.last_success_at)}
      {s.last_fetched != null && ` · ${s.last_fetched} records`}
      {failing && (
        <>
          <br />
          <strong>Last error</strong> ({when(s.last_error_at)}, {s.consecutive_failures}× in a row): {s.last_error}
        </>
      )}
    </p>
  )
}

function Chips({ title, items, empty }: { title: string; items: string[]; empty?: string }) {
  if (!items.length && !empty) return null
  return (
    <div className="source-chips">
      <span>{title}:</span>
      {items.length ? items.map((i) => <em key={i}>{readable(i)}</em>) : <small>{empty}</small>}
    </div>
  )
}

function Limits({ items }: { items: string[] }) {
  if (!items.length) return null
  return (
    <ul className="source-limits">
      {items.map((l) => <li key={l}>{l}</li>)}
    </ul>
  )
}

/** Import a company's careers board — the legitimate way to cover
 *  India-based employers that publish on Greenhouse/Lever/Ashby/Recruitee/Workable. */
function BoardImport({ boards, onImported }: { boards: CatalogSource[]; onImported: () => void }) {
  const [source, setSource] = useState('')
  const [board, setBoard] = useState('')
  const [keywords, setKeywords] = useState('')
  const [location, setLocation] = useState('India')
  const [busy, setBusy] = useState(false)
  const [result, setResult] = useState<ImportBoardResult | null>(null)
  const [error, setError] = useState('')
  const selected = boards.find((b) => b.id === source)

  async function submit(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError('')
    setResult(null)
    try {
      setResult(await importBoard(source, board.trim(), keywords, location))
      onImported()
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Import failed')
    } finally {
      setBusy(false)
    }
  }

  return (
    <form className="board-import" onSubmit={submit}>
      <h2>Import a company careers board</h2>
      <p className="sources-muted">
        Paste a careers page URL (or pick the platform and enter the company slug). Only postings matching the keywords and location are saved.
      </p>
      <div className="board-fields">
        <label>
          Platform
          <select value={source} onChange={(e) => setSource(e.target.value)}>
            <option value="">Detect from URL</option>
            {boards.map((b) => (
              <option key={b.id} value={b.id} disabled={!b.enabled}>{b.name}{b.enabled ? '' : ' (disabled)'}</option>
            ))}
          </select>
        </label>
        <label className="board-wide">
          Careers URL or company slug
          <input required value={board} onChange={(e) => setBoard(e.target.value)} placeholder={selected?.board_hint ?? 'https://jobs.lever.co/acme'} inputMode="url" />
        </label>
        <label>
          Title keywords (comma-separated)
          <input value={keywords} onChange={(e) => setKeywords(e.target.value)} placeholder="engineer, developer" />
        </label>
        <label>
          Location
          <select value={location} onChange={(e) => setLocation(e.target.value)}>
            {LOCATIONS.map((l) => <option key={l} value={l}>{l || 'Any location'}</option>)}
          </select>
        </label>
      </div>
      <button className="jobs-primary" disabled={busy || !board.trim()}>{busy ? 'Importing…' : 'Import board'}</button>
      {error && <p className="board-error" role="alert">{error}</p>}
      {result && (
        <p className="board-result" role="status">
          {result.source} / {result.board}: {result.fetched} postings fetched · {result.imported} new · {result.updated} updated · {result.duplicates} linked
          as duplicates · {result.unchanged} unchanged{result.missing_from_board > 0 ? ` · ${result.missing_from_board} saved jobs no longer listed` : ''}
        </p>
      )}
    </form>
  )
}
