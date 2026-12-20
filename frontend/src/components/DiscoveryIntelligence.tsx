import { useCallback, useEffect, useState } from 'react'
import { retryDiscovery } from '../api/discovery'
import {
  checkSearxng, getIntelligence, getIntelligenceAdmin,
  type IntelAdmin, type IntelOverview, type IntelQuery, type SourceMetrics,
} from '../api/discoveryIntel'
import { REGION_LABEL, sourceName, type Region } from '../api/jobs'
import { readable, relative, when } from '../lib/format'
import { Badge, Busy, EmptyState, Notice } from './ui/Feedback'
import HelpLink from '../help/HelpLink'
import './DiscoveryIntelligence.css'

const pct = (v: number | null | undefined) => (v == null ? '—' : `${Math.round(v * 100)}%`)
const num = (v: number | null | undefined) => (v == null ? 'not recorded' : v.toLocaleString())
const regionLabel = (r: string) => (r === 'not_classified' ? 'Not classified yet' : REGION_LABEL[r as Region] ?? readable(r))
const HEALTH_TONE: Record<SourceMetrics['health'], 'ok' | 'warn' | 'bad' | 'neutral'> = { healthy: 'ok', degraded: 'warn', failing: 'bad', idle: 'neutral' }

/** Horizontal bar: value relative to the largest in its group. */
function Bar({ value, max, label }: { value: number; max: number; label: string }) {
  const width = max > 0 ? Math.max(2, Math.round((value / max) * 100)) : 0
  return (
    <div className="di-bar" role="img" aria-label={`${label}: ${value}`}>
      <span className="di-bar-fill" style={{ width: `${width}%` }} />
      <span className="di-bar-value">{value.toLocaleString()}</span>
    </div>
  )
}

/**
 * Discovery Intelligence: what discovery actually produced, per run, source
 * and region. Every figure comes from stored run records; measures added
 * later show "not recorded" for older runs instead of an estimate.
 * Administrators also see metered provider usage and the shared registry.
 */
export default function DiscoveryIntelligence({ isAdmin }: { isAdmin: boolean }) {
  const [q, setQ] = useState<IntelQuery>({ scope: 'any' })
  const [data, setData] = useState<IntelOverview | null>(null)
  const [admin, setAdmin] = useState<IntelAdmin | null>(null)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [busy, setBusy] = useState('')

  const load = useCallback(async () => {
    try {
      setData(await getIntelligence(q))
      if (isAdmin) setAdmin(await getIntelligenceAdmin())
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load discovery intelligence')
    }
  }, [q, isAdmin])
  useEffect(() => { void load() }, [load])

  async function act(name: string, fn: () => Promise<string>) {
    setBusy(name)
    setNotice('')
    try {
      setNotice(await fn())
      await load()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Action failed')
    } finally {
      setBusy('')
    }
  }

  const set = (patch: Partial<IntelQuery>) => setQ((x) => ({ ...x, ...patch }))
  if (!data) return error ? <Notice kind="error" onRetry={() => void load()}>{error}</Notice> : <Busy label="Loading discovery intelligence" />
  const t = data.totals
  const maxRegion = Math.max(0, ...data.regions.map((r) => r.jobs_now))
  const maxReason = Math.max(0, ...Object.values(t.rejected_reasons))

  return (
    <div className="di">
      <p className="muted">
        Measured from your stored discovery runs ({data.from} – {data.to}). <HelpLink article="discovery-intelligence">What these numbers mean</HelpLink>
      </p>
      <div className="di-filters">
        <label>From <input type="date" value={q.from ?? ''} onChange={(e) => set({ from: e.target.value || undefined })} /></label>
        <label>To <input type="date" value={q.to ?? ''} onChange={(e) => set({ to: e.target.value || undefined })} /></label>
        <label>Scope
          <select value={q.scope ?? 'any'} onChange={(e) => set({ scope: e.target.value })}>
            <option value="any">Every run</option><option value="india">India runs</option><option value="global">Global runs</option><option value="all">All-jobs runs</option>
          </select>
        </label>
        <label>Source
          <select value={q.source ?? ''} onChange={(e) => set({ source: e.target.value || undefined })}>
            <option value="">All sources</option>
            {data.sources.map((s) => <option key={s.source} value={s.source}>{sourceName(s.source)}</option>)}
          </select>
        </label>
      </div>
      {error && <Notice kind="error">{error}</Notice>}
      {notice && <Notice kind="success">{notice}</Notice>}
      {data.total_runs > 0 && data.measured_runs < data.total_runs && (
        <Notice kind="warning">
          {data.total_runs - data.measured_runs} of {data.total_runs} runs in this range were recorded before the newer measures (duplicate candidates, expiries,
          reasons, regions, missing descriptions). Those values are shown as “not recorded”, never estimated.
        </Notice>
      )}

      {data.total_runs === 0 ? <EmptyState title="No discovery runs in this range">Run discovery or widen the date range.</EmptyState> : (
        <>
          <div className="stat-row di-stats">
            <div className="stat"><strong>{t.discovered.toLocaleString()}</strong><span>Listings found</span></div>
            <div className="stat"><strong>{t.inserted.toLocaleString()}</strong><span>New unique jobs</span></div>
            <div className="stat"><strong>{t.unchanged.toLocaleString()}</strong><span>Previously known</span></div>
            <div className="stat"><strong>{t.updated.toLocaleString()}</strong><span>Updated</span></div>
            <div className="stat"><strong>{t.duplicates.toLocaleString()}</strong><span>Linked duplicates</span></div>
            <div className="stat"><strong>{num(t.duplicate_candidates)}</strong><span>Possible duplicates</span></div>
            <div className="stat"><strong>{num(t.expired)}</strong><span>Expired (inferred)</span></div>
            <div className="stat"><strong>{t.rejected.toLocaleString()}</strong><span>Extraction failures</span></div>
          </div>
          <p className="muted small">Average run duration {t.avg_duration_seconds == null ? '—' : `${Math.round(t.avg_duration_seconds)} s`} · {data.total_runs} runs.</p>

          <section className="review-card">
            <h3>Regions</h3>
            <p className="muted small">Jobs now = your saved jobs per region today (live). Saved in range = postings saved by measured runs in the selected range.</p>
            <div className="table-scroll"><table className="ops-table">
              <thead><tr><th>Region</th><th>Jobs now</th><th>Strong or good fit</th><th>Applications</th><th>Saved in range</th></tr></thead>
              <tbody>{data.regions.map((r) => (
                <tr key={r.region}>
                  <td>{regionLabel(r.region)}</td>
                  <td><Bar value={r.jobs_now} max={maxRegion} label={regionLabel(r.region)} /></td>
                  <td>{r.strong_or_good_fit}</td><td>{r.applications}</td><td>{num(r.saved_in_range)}</td>
                </tr>
              ))}</tbody>
            </table></div>
          </section>

          {Object.keys(t.rejected_reasons).length > 0 && (
            <section className="review-card">
              <h3>Why postings were not saved</h3>
              <div className="table-scroll"><table className="ops-table"><tbody>
                {Object.entries(t.rejected_reasons).map(([k, v]) => (
                  <tr key={k}><td>{readable(k)}</td><td><Bar value={v} max={maxReason} label={readable(k)} /></td></tr>
                ))}
              </tbody></table></div>
            </section>
          )}

          <section className="review-card">
            <h3>Sources</h3>
            <div className="table-scroll"><table className="ops-table">
              <thead><tr><th>Source</th><th>Health</th><th>Last success</th><th>Last failure</th><th>Found</th><th>New</th><th>Duplicate rate</th><th>Extraction success</th><th>Avg time</th><th>No description</th><th>Regions</th></tr></thead>
              <tbody>{data.sources.map((s) => (
                <tr key={s.source}>
                  <td>{sourceName(s.source)}</td>
                  <td><Badge tone={HEALTH_TONE[s.health]}>{s.health}</Badge>{s.last_error && <div className="small pipe-error" title={s.last_error}>{s.last_error.slice(0, 80)}</div>}</td>
                  <td title={when(s.last_success_at)}>{relative(s.last_success_at) || '—'}</td>
                  <td title={when(s.last_failure_at)}>{relative(s.last_failure_at) || '—'}</td>
                  <td>{num(s.fetched)}</td><td>{num(s.inserted)}</td>
                  <td>{pct(s.duplicate_rate)}</td><td>{pct(s.extraction_success_rate)}</td>
                  <td>{s.avg_duration_ms == null ? '—' : `${(s.avg_duration_ms / 1000).toFixed(1)} s`}</td>
                  <td>{s.measured_runs ? num(s.missing_description) : 'not recorded'}</td>
                  <td className="small">{Object.keys(s.regions).length ? Object.entries(s.regions).map(([k, v]) => `${regionLabel(k)} ${v}`).join(' · ') : '—'}</td>
                </tr>
              ))}</tbody>
            </table></div>
            <div className="row">
              <button className="btn btn-secondary btn-sm" disabled={busy === 'retry'} onClick={() => void act('retry', async () => (await retryDiscovery()).message)}>Retry failed sources</button>
            </div>
          </section>

          <section className="review-card">
            <h3>Run history</h3>
            <div className="table-scroll"><table className="ops-table">
              <thead><tr><th>Started</th><th>Scope</th><th>Profile</th><th>Status</th><th>Found</th><th>New</th><th>Known</th><th>Updated</th><th>Linked</th><th>Possible dup.</th><th>Out of scope</th><th>Duration</th><th>Failures</th></tr></thead>
              <tbody>{data.runs.map((r) => (
                <tr key={r.id}>
                  <td title={when(r.started_at)}>{relative(r.started_at)}</td>
                  <td>{r.scope ? readable(r.scope) : '—'}</td>
                  <td>{r.profile_name ?? 'Quick search'}</td>
                  <td>{readable(r.status)}</td>
                  <td>{r.discovered}</td><td>{r.inserted}</td><td>{r.unchanged}</td><td>{r.updated}</td><td>{r.duplicates}</td>
                  <td>{num(r.duplicate_candidates)}</td><td>{num(r.outside_scope)}</td>
                  <td>{r.duration_seconds == null ? '—' : `${Math.round(r.duration_seconds)} s`}</td>
                  <td className="small">{r.failed_sources.length ? r.failed_sources.map((f) => `${sourceName(f.source)}: ${f.error ?? 'failed'}`).join('; ') : '—'}</td>
                </tr>
              ))}</tbody>
            </table></div>
          </section>
        </>
      )}

      {isAdmin && admin && (
        <section className="review-card">
          <h3>Metered providers <span className="muted small">(administrators)</span></h3>
          <div className="table-scroll"><table className="ops-table">
            <thead><tr><th>Provider</th><th>Available</th><th>Today</th><th>This month</th><th>Caps (day / month / run)</th><th>Budget</th><th>Configured price</th></tr></thead>
            <tbody>{admin.providers.map((p) => (
              <tr key={p.provider}>
                <td>{p.provider === 'brave' ? 'Brave Search' : 'SearXNG'}</td>
                <td>{p.available ? 'yes' : p.enabled_setting === false ? 'disabled' : 'not configured'}</td>
                <td>{p.requests_today}</td><td>{p.requests_this_month}</td>
                <td>{p.daily_limit} / {p.monthly_limit ?? '—'} / {p.per_run_limit ?? '—'}</td>
                <td>{p.budget_exhausted ? <Badge tone="bad">Exhausted</Badge> : <Badge tone="ok">Within caps</Badge>}</td>
                <td className="small">{p.configured_price_per_1000_usd == null ? 'not entered' : `$${p.configured_price_per_1000_usd} / 1000 → about $${(p.estimated_cost_this_month_usd ?? 0).toFixed(2)} this month (from recorded requests × your price)`}</td>
              </tr>
            ))}</tbody>
          </table></div>
          <div className="row">
            <button className="btn btn-ghost btn-sm" disabled={busy === 'searx'} onClick={() => void act('searx', async () => {
              const r = await checkSearxng()
              return r.ok ? `SearXNG answered with ${r.results} results.` : `SearXNG check failed: ${r.error}`
            })}>Check SearXNG now</button>
          </div>
          {admin.history.length > 0 && (
            <details><summary>Monthly history</summary>
              <div className="table-scroll"><table className="ops-table">
                <thead><tr><th>Month</th><th>Provider</th><th>Requests</th><th>Results</th><th>Rate limited</th><th>Errors</th></tr></thead>
                <tbody>{admin.history.map((h) => <tr key={`${h.month}-${h.provider}`}><td>{h.month.slice(0, 7)}</td><td>{h.provider}</td><td>{h.requests}</td><td>{h.results}</td><td>{h.rate_limited}</td><td>{h.errors}</td></tr>)}</tbody>
              </table></div>
            </details>
          )}
          <h4>Employer registry</h4>
          <p className="small">{admin.registry.map((r) => `${readable(r.kind)} ${r.status}: ${r.count}`).join(' · ') || 'Empty'}</p>
          {admin.failing_targets.length > 0 && (
            <details><summary>Failing or blocked targets ({admin.failing_targets.length})</summary>
              <div className="table-scroll"><table className="ops-table">
                <thead><tr><th>Kind</th><th>Source</th><th>Board / host</th><th>Status</th><th>Failures</th><th>Last attempt</th><th>Last error</th></tr></thead>
                <tbody>{admin.failing_targets.map((f) => <tr key={`${f.source}-${f.identifier}`}><td>{readable(f.kind)}</td><td>{f.source}</td><td>{f.identifier}</td><td>{f.status}</td><td>{f.consecutive_failures}</td><td>{relative(f.last_attempt_at)}</td><td className="small">{f.last_error ?? ''}</td></tr>)}</tbody>
              </table></div>
            </details>
          )}
        </section>
      )}
    </div>
  )
}
