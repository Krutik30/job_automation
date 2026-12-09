import { useEffect, useRef, useState, type FormEvent } from 'react'
import { getAiStatus, getLatestSearchRun, getSearchPreferences, getSearchRun, startSearch, type AiStatus, type SearchRun } from '../api/jobs'

interface Props {
  /** Reload the job list (called while a search or analysis progresses). */
  onJobsChanged: () => void | Promise<void>
}

const SEARCH_POLL_MS = 2000
const ANALYSIS_POLL_MS = 5000

function analysisLabel(run: SearchRun): string {
  switch (run.analysis_state) {
    case 'running': return `AI analysis running${run.ai_model ? ` (${run.ai_model})` : ''}…`
    case 'completed': return 'AI analysis finished'
    case 'skipped': return 'AI analysis skipped'
    case 'stopped': return 'AI analysis paused'
    case 'handed_off': return 'AI analysis continued in a newer search'
    default: return 'AI analysis not started'
  }
}

export default function JobSearchPanel({ onJobsChanged }: Props) {
  const [keywords, setKeywords] = useState('')
  const [run, setRun] = useState<SearchRun | null>(null)
  const [starting, setStarting] = useState(false)
  const [error, setError] = useState('')
  const [ai, setAi] = useState<AiStatus | null>(null)
  const wasSearching = useRef(false)

  useEffect(() => {
    getSearchPreferences().then(p => setKeywords(p.keywords.join(', '))).catch(() => { /* backend not ready */ })
    getLatestSearchRun().then(setRun).catch(() => { /* no searches yet */ })
    getAiStatus().then(setAi).catch(() => { /* status is informational */ })
  }, [])

  // Poll while the search or its AI analysis is running.
  useEffect(() => {
    if (!run) return
    const searching = run.status === 'running'
    const analyzing = run.analysis_state === 'running'
    if (wasSearching.current && !searching) void onJobsChanged()
    wasSearching.current = searching
    if (!searching && !analyzing) return
    const timer = window.setTimeout(async () => {
      try {
        const next = await getSearchRun(run.id)
        setRun(next)
        // During analysis, reload so new scores appear as they are saved.
        if (!searching) void onJobsChanged()
      } catch (e) {
        setError(e instanceof Error ? e.message : 'Could not read search progress')
      }
    }, searching ? SEARCH_POLL_MS : ANALYSIS_POLL_MS)
    return () => window.clearTimeout(timer)
  }, [run, onJobsChanged])

  async function search(e?: FormEvent) {
    e?.preventDefault()
    setStarting(true)
    setError('')
    try {
      const list = keywords.split(',').map(k => k.trim()).filter(Boolean)
      const started = await startSearch(list)
      setRun(started)
      void getAiStatus().then(setAi).catch(() => undefined)
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Search failed to start')
    } finally {
      setStarting(false)
    }
  }

  const searching = starting || run?.status === 'running'

  return (
    <section className="search-panel" aria-live="polite">
      <form className="search-row" onSubmit={search}>
        <div className="search-copy">
          <strong>Find new jobs</strong>
          <span>Searches free public feeds (Remotive, Jobicy, Remote OK), saves matches to your inbox and scores them with your local Ollama model.</span>
        </div>
        <div className="search-controls">
          <input aria-label="Search keywords" value={keywords} onChange={e => setKeywords(e.target.value)} placeholder="Keywords, comma separated (e.g. rust, backend engineer)" disabled={searching} />
          <button type="submit" className="search-now" disabled={searching}>{searching ? 'Searching…' : '⌕ Search Now'}</button>
        </div>
      </form>

      {ai && <p className={`ai-badge ${ai.reachable && ai.model_available ? 'ai-ok' : 'ai-warn'}`}>
        {ai.reachable && ai.model_available
          ? `Ollama connected · model ${ai.model}`
          : `AI analysis unavailable: ${ai.error ?? 'Ollama is not ready'}${ai.available_models.length ? ` (installed models: ${ai.available_models.join(', ')})` : ''}`}
      </p>}

      {error && <div className="alert alert-error" role="alert"><strong>Search failed</strong><p>{error}</p></div>}

      {run && <div className="search-result">
        {run.notice && <p className="search-notice">{run.notice}</p>}
        <div className="search-status">
          <span className={`run-pill run-${run.status}`}>{run.status === 'running' ? 'Searching sources…' : run.status === 'partial' ? 'Completed with source errors' : run.status === 'failed' ? 'Search failed' : 'Search completed'}</span>
          <span className="search-time">Started {new Date(run.started_at).toLocaleString()}</span>
        </div>
        {run.status !== 'running' && <div className="search-counts">
          <div><b>{run.sources_succeeded.length}/{run.sources_attempted.length}</b><span>Sources OK</span></div>
          <div><b>{run.discovered}</b><span>Discovered</span></div>
          <div><b>{run.inserted}</b><span>New</span></div>
          <div><b>{run.updated}</b><span>Updated</span></div>
          <div><b>{run.unchanged + run.duplicates}</b><span>Already saved</span></div>
          <div><b>{run.skipped}</b><span>Skipped</span></div>
          <div><b>{run.rejected + run.failed}</b><span>Rejected / failed</span></div>
          <div><b>{run.analyzed}</b><span>AI analyzed</span></div>
          <div><b>{run.awaiting_analysis}</b><span>Awaiting AI</span></div>
        </div>}
        {run.status !== 'running' && <p className={`analysis-line analysis-${run.analysis_state}`}>{analysisLabel(run)}{run.analysis_message ? ` — ${run.analysis_message}` : ''}</p>}
        {run.sources_failed.length > 0 && <ul className="source-errors">
          {run.sources_failed.map(f => <li key={f.source}><strong>{f.name}:</strong> {f.error}</li>)}
        </ul>}
        {run.status !== 'running' && run.source_results.length > 0 && <div className="source-breakdown">
          {run.source_results.map(s => <span key={s.source} className={`source-chip source-${s.status}`}>
            {s.name}: {s.status === 'failed' ? 'failed' : `${s.fetched} fetched · ${s.matched} matched · ${s.inserted} new`}
          </span>)}
        </div>}
        {run.error && <p className="source-errors">{run.error}</p>}
      </div>}
    </section>
  )
}
