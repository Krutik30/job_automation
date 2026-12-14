import { useCallback, useEffect, useState } from 'react'
import { getDiscoveryDashboard, type DiscoveryDashboard as Data, type SourceTotals } from '../api/discovery'
import { relative } from '../lib/format'

const sum = (rows: SourceTotals[], key: keyof SourceTotals['discovery']) =>
  rows.reduce((n, r) => n + (typeof r.discovery[key] === 'number' ? (r.discovery[key] as number) : 0), 0)

/**
 * Discovery dashboard: which discovery methods are active, what the latest
 * runs did (queries, boards, pages, extraction, duplicates, expiry, quota),
 * and how many unique jobs each source and profile contributed. Your own
 * runs only; the company/board registry is shared public data.
 */
export default function DiscoveryDashboard() {
  const [data, setData] = useState<Data | null>(null)
  const [error, setError] = useState('')
  const load = useCallback(async () => {
    try {
      setData(await getDiscoveryDashboard())
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load the discovery dashboard')
    }
  }, [])
  useEffect(() => {
    void load()
  }, [load])

  if (error) return <div className="alert alert-error" role="alert"><p>{error}</p></div>
  if (!data) return <p className="muted">Loading discovery coverage…</p>
  const s = data.sources
  const totals = {
    valid: s.reduce((n, r) => n + r.valid, 0),
    accepted: s.reduce((n, r) => n + r.accepted, 0),
    duplicates: s.reduce((n, r) => n + r.duplicates, 0),
    rejected: s.reduce((n, r) => n + r.rejected, 0),
  }
  const boards = data.registry.filter((r) => r.kind === 'ats_board')
  const sites = data.registry.filter((r) => r.kind === 'career_site')

  return (
    <section className="review-card discovery-dashboard" aria-label="Discovery coverage">
      <div className="row" style={{ justifyContent: 'space-between' }}>
        <h3>Discovery coverage</h3>
        <button className="btn btn-ghost btn-sm" onClick={() => void load()}>Refresh</button>
      </div>

      <h4>Discovery methods</h4>
      <ul className="config-list">
        {data.layers.map((l) => (
          <li key={l.id} className="config-row">
            <div><strong>{l.name}</strong><div className="muted small">{l.detail}</div></div>
            <span className={`tag ${l.active ? 'tag-new' : ''}`}>{l.active ? 'Active' : 'Inactive'}</span>
          </li>
        ))}
        <li className="config-row">
          <div><strong>Job APIs and feeds</strong><div className="muted small">Remotive, Jobicy, Remote OK; Adzuna and Jooble when keys are set</div></div>
          <span className="tag tag-new">Active</span>
        </li>
      </ul>

      <h4>Last {data.runs_considered} runs (yours)</h4>
      <div className="stat-row">
        <div className="stat"><strong>{sum(s, 'queries')}</strong><span>Search queries</span></div>
        <div className="stat"><strong>{sum(s, 'boards_discovered')} / {sum(s, 'sites_discovered')}</strong><span>New boards / career sites</span></div>
        <div className="stat"><strong>{sum(s, 'pages_inspected')}</strong><span>Pages inspected</span></div>
        <div className="stat"><strong>{totals.valid}</strong><span>Jobs extracted</span></div>
        <div className="stat"><strong>{totals.accepted}</strong><span>Valid jobs accepted</span></div>
        <div className="stat"><strong>{totals.duplicates}</strong><span>Duplicates merged</span></div>
        <div className="stat"><strong>{sum(s, 'expired')}</strong><span>Expired detected</span></div>
        <div className="stat"><strong>{sum(s, 'extraction_failures') + totals.rejected}</strong><span>Extraction failures</span></div>
        <div className="stat"><strong>{sum(s, 'robots_blocked') + sum(s, 'restricted_skipped')}</strong><span>Not fetched (robots / restricted sites)</span></div>
        <div className="stat"><strong>{sum(s, 'rate_limited')}</strong><span>Rate-limit / quota hits</span></div>
        <div className="stat"><strong>{data.analysis_queued}</strong><span>Queued for AI analysis</span></div>
        <div className="stat"><strong>{data.low_confidence_jobs}</strong><span>Uncertain extractions</span></div>
      </div>

      {data.providers.length > 0 && (
        <>
          <h4>Search providers (today, whole backend)</h4>
          <ul className="config-list">
            {data.providers.map((p) => (
              <li key={p.provider} className="config-row">
                <div>
                  <strong>{p.provider === 'brave' ? 'Brave Search API' : p.provider === 'searxng' ? 'SearXNG' : p.provider}</strong>
                  <div className="muted small">
                    {p.results_today} results · {p.rate_limited_today} rate-limited · {p.errors_today} errors
                    {p.last_error ? ` · last error: ${p.last_error}` : ''}
                  </div>
                </div>
                <span className={`tag ${p.requests_today >= p.daily_limit ? '' : 'tag-new'}`}>{p.requests_today} / {p.daily_limit} requests</span>
              </li>
            ))}
          </ul>
        </>
      )}

      <h4>Per source</h4>
      <div className="table-wrap">
        <table className="data-table">
          <thead>
            <tr><th>Source</th><th>Runs</th><th>Extracted</th><th>Accepted</th><th>New</th><th>Duplicates</th><th>Last success</th><th>Last error</th></tr>
          </thead>
          <tbody>
            {s.map((r) => (
              <tr key={r.source}>
                <td>{r.name}</td>
                <td>{r.runs}{r.failed_runs ? ` (${r.failed_runs} failed)` : ''}</td>
                <td>{r.valid}</td>
                <td>{r.accepted}</td>
                <td>{r.inserted}</td>
                <td>{r.duplicates}</td>
                <td>{r.last_success_at ? relative(r.last_success_at) : '—'}</td>
                <td className="small">{r.last_error ?? (r.discovery.quota_exhausted ? 'Daily quota reached' : '—')}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <h4>Company registry (shared)</h4>
      <p className="small">
        {boards.reduce((n, r) => n + r.total, 0)} ATS boards ({boards.reduce((n, r) => n + r.active, 0)} active,{' '}
        {boards.reduce((n, r) => n + r.failing + r.blocked, 0)} failing or blocked) ·{' '}
        {sites.reduce((n, r) => n + r.total, 0)} career sites · {data.registry.reduce((n, r) => n + r.discovered_24h, 0)} discovered in 24 h
      </p>

      <h4>Unique jobs</h4>
      <p className="small">
        {data.unique_jobs.map((u) => `${u.source}: ${u.jobs}`).join(' · ') || 'None yet'}
      </p>
      {data.profiles.length > 0 && (
        <p className="small">
          Per profile: {data.profiles.map((p) => `${p.name}: ${p.matched_jobs} jobs from ${p.sources} sources`).join(' · ')}
        </p>
      )}
      <p className="muted small">
        Restricted portals (LinkedIn, Naukri, Indeed and others) are never fetched automatically; add their postings with “Import from a job URL”.
        {data.expired_jobs > 0 ? ` ${data.expired_jobs} of your jobs are marked expired.` : ''}
      </p>
    </section>
  )
}
