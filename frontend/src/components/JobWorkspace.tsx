import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { safeUrl } from '../lib/format'
import {
  freshnessLabel,
  getWorkspace,
  patchJob,
  sourceName,
  updateLifecycle,
  type Analysis,
  type FitAnalysis,
  type JdAnalysis,
  type Job,
  type JobStatus,
  type Workspace,
} from '../api/jobs'
import './JobWorkspace.css'

/** Job Opportunity Workspace: everything about one canonical job.
 *  Sections are a list so Resume / Application / Interview tabs can be
 *  filled in by later milestones without restructuring. */
type TabId = 'overview' | 'description' | 'jd' | 'fit' | 'sources' | 'activity' | 'resume' | 'application' | 'interview'
const TABS: Array<{ id: TabId; label: string; planned?: string }> = [
  { id: 'overview', label: 'Overview' },
  { id: 'description', label: 'Description' },
  { id: 'jd', label: 'JD analysis' },
  { id: 'fit', label: 'Job fit' },
  { id: 'sources', label: 'Sources' },
  { id: 'activity', label: 'Activity' },
  { id: 'resume', label: 'Resume' },
  { id: 'application', label: 'Application', planned: 'Milestones 3–4' },
  { id: 'interview', label: 'Interview', planned: 'Milestone 5' },
]

const STATUSES: JobStatus[] = ['new', 'awaiting_review', 'reviewed', 'shortlisted', 'rejected', 'applied']
const readable = (s?: string | null) => (s ?? '').replaceAll('_', ' ').replace(/\b\w/g, (c) => c.toUpperCase())
const when = (d?: string | null) => (d ? new Date(d).toLocaleString() : '—')

/** What each fit/skill status means; "not evidenced" is NOT a mismatch. */
const STATUS_TEXT: Record<string, string> = {
  match: 'Matches your saved evidence',
  partial: 'Partly covered by your evidence',
  does_not_match: 'Confirmed mismatch with your saved records',
  not_evidenced: 'No saved record mentions it (missing evidence, not a confirmed gap)',
  not_assessed: 'Not stated in the job or not enough data — excluded from the score',
  demonstrated: 'Used in a saved experience or project',
  learning: 'Learning / interested only — not counted as experience',
  strong: 'Strong evidence: used in a saved experience or project',
  transferable: 'Related experience may transfer — not counted as a match',
  missing: 'Missing evidence — never claimed',
  unverified: 'Not assessed',
}
const SOURCE_MATCH: Record<string, string> = {
  origin: 'Original posting',
  same_url: 'Same posting / apply URL',
  same_content: 'Same company, title, location and near-identical description',
}

interface Props {
  job: Job
  analysis: Analysis | null
  /** Legacy (pre-Milestone 2) analysis view, rendered by the inbox. */
  legacyMatch?: ReactNode
  analyzing: boolean
  analyzeLabel: string
  /** Increments when the parent knows workspace data changed (analysis done, status). */
  version: number
  onAnalyze: () => void
  onChangeStatus: (status: JobStatus) => void
  onJobUpdated: (job: Job) => void
  onOpenResumeStudio?: () => void
  /** Milestone 4: start/open the application package for this job. */
  onPrepareApplication?: () => void
  preparing?: boolean
  onDelete: () => void
  onClose: () => void
  /** overlay (default): modal side sheet / full screen on phones.
   *  panel: docked in the Discover page's right column. */
  variant?: 'overlay' | 'panel'
}

export default function JobWorkspace(props: Props) {
  const { job, analysis, analyzing, version, onClose } = props
  const [tab, setTab] = useState<TabId>('overview')
  const [ws, setWs] = useState<Workspace | null>(null)
  const [error, setError] = useState('')

  const load = useCallback(async () => {
    try {
      const data = await getWorkspace(job.id)
      setWs((current) => (data.job.id === job.id ? data : current))
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load the job workspace')
    }
  }, [job.id])

  useEffect(() => {
    let active = true
    getWorkspace(job.id)
      .then((data) => active && setWs(data))
      .catch((e) => active && setError(e instanceof Error ? e.message : 'Could not load the job workspace'))
    return () => {
      active = false
    }
  }, [job.id, version])

  // Escape closes the workspace (keyboard / desktop).
  useEffect(() => {
    if (props.variant === 'panel') return
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose, props.variant])

  const shown = ws?.job.id === job.id ? ws : null
  const fit = (analysis ?? shown?.analysis)?.fit_analysis
  const jd = (analysis ?? shown?.analysis)?.jd_analysis
  const apply = safeUrl(job.apply_url) || safeUrl(job.job_url)

  const panel = props.variant === 'panel'
  const body = (
      <section
        className={`ws ${panel ? 'ws-docked' : ''}`}
        role={panel ? 'region' : 'dialog'}
        aria-modal={panel ? undefined : true}
        aria-labelledby="ws-title"
        onClick={(e) => e.stopPropagation()}
      >
        <header className="ws-head">
          <button className="ws-close" aria-label="Close job" onClick={onClose}>
            ×
          </button>
          <p className="eyebrow">JOB WORKSPACE</p>
          <h2 id="ws-title">{job.title}</h2>
          <p className="ws-sub">
            {job.company} · {job.location || 'Location not specified'} · {readable(job.work_arrangement ?? 'unknown')}
          </p>
          <div className="ws-chips">
            {shown && <span className={`ws-chip fresh-${shown.freshness.state}`} title={shown.freshness.reason}>{freshnessLabel(shown.freshness.state)}</span>}
            <span className={`ws-chip status-${job.status}`}>{readable(job.status)}</span>
            {(fit?.score ?? job.fit_score) != null && <span className="ws-chip ws-fit">{fit?.score ?? job.fit_score}% fit</span>}
          </div>
          <nav className="ws-tabs" aria-label="Job sections">
            {TABS.map((t) => (
              <button key={t.id} className={tab === t.id ? 'active' : ''} aria-current={tab === t.id ? 'page' : undefined} onClick={() => setTab(t.id)}>
                {t.label}
                {t.planned && <small> · planned</small>}
              </button>
            ))}
          </nav>
        </header>

        <div className="ws-body">
          {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
          {tab === 'overview' && <Overview {...props} ws={shown} fit={fit} reload={load} />}
          {tab === 'description' && (
            <div className="ws-description">
              {job.description ? <p>{job.description}</p> : <p className="ws-muted">No description saved. Edit the job or re-import it to enable analysis.</p>}
            </div>
          )}
          {tab === 'jd' && <JdView jd={jd} />}
          {tab === 'fit' && (fit?.components?.length ? <FitView fit={fit} /> : props.legacyMatch ?? <p className="ws-muted">Not analyzed yet. Use “Analyze fit” to score this job against your saved career evidence.</p>)}
          {tab === 'sources' && <SourcesView ws={shown} />}
          {tab === 'activity' && <ActivityView ws={shown} />}
          {tab === 'resume' && (
            <div className="ws-planned">
              <p>Tailor an evidence-backed resume for this job in Resume Studio.</p>
              {props.onOpenResumeStudio && <button className="jobs-primary" title="Select the career evidence for this job and compose a tailored resume" onClick={props.onOpenResumeStudio}>Open in Resume Studio</button>}
            </div>
          )}
          {(tab === 'application' || tab === 'interview') && (
            <div className="ws-planned">
              <p>{tab === 'application' ? 'Application tracking' : 'Interview preparation'} will appear here in a later milestone. Nothing is ever submitted on your behalf.</p>
            </div>
          )}
        </div>

        {/* Sticky action bar: thumb-reachable on phones. */}
        <footer className="ws-actions">
          <select aria-label="Job status" value={job.status} onChange={(e) => props.onChangeStatus(e.target.value as JobStatus)}>
            {STATUSES.map((s) => <option key={s} value={s}>{readable(s)}</option>)}
          </select>
          <button className="ws-btn ws-shortlist" onClick={() => props.onChangeStatus(job.status === 'shortlisted' ? 'reviewed' : 'shortlisted')}>
            {job.status === 'shortlisted' ? '★ Interested' : '☆ Interested'}
          </button>
          <button className="ws-btn ws-reject" disabled={job.status === 'rejected'} onClick={() => props.onChangeStatus('rejected')}>Reject</button>
          <button className="jobs-secondary" onClick={props.onAnalyze} disabled={analyzing}>{analyzing ? props.analyzeLabel : 'Analyze fit'}</button>
          {props.onPrepareApplication && (
            <button className="jobs-primary" onClick={props.onPrepareApplication} disabled={props.preparing}>
              {props.preparing ? 'Preparing…' : 'Prepare application'}
            </button>
          )}
          {apply && <a className="jobs-apply" href={apply} target="_blank" rel="noreferrer">Apply ↗</a>}
        </footer>
      </section>
  )
  return panel ? body : <div className="ws-overlay" onClick={onClose}>{body}</div>
}

function Overview({ job, ws, fit, reload, onJobUpdated, onDelete, onOpenResumeStudio }: Props & { ws: Workspace | null; fit?: FitAnalysis; reload: () => Promise<void> }) {
  const [notes, setNotes] = useState(job.notes ?? '')
  const [saving, setSaving] = useState(false)
  const [msg, setMsg] = useState('')
  const [override, setOverride] = useState('')

  async function saveNotes() {
    setSaving(true)
    setMsg('')
    try {
      onJobUpdated(await patchJob(job.id, { notes }))
      setMsg('Notes saved')
      await reload()
    } catch (e) {
      setMsg(e instanceof Error ? e.message : 'Could not save notes')
    } finally {
      setSaving(false)
    }
  }
  async function setLifecycle(value: string) {
    setOverride(value)
    try {
      await updateLifecycle(job.id, value === 'auto' ? null : (value as 'active' | 'expired' | 'closed'))
      await reload()
    } catch (e) {
      setMsg(e instanceof Error ? e.message : 'Could not update freshness')
    }
  }

  const f = ws?.freshness
  return (
    <div className="ws-grid">
      <dl className="ws-facts">
        <Fact k="Company" v={job.company} />
        <Fact k="Location" v={job.location} />
        <Fact k="Work mode" v={readable(job.work_arrangement)} />
        <Fact k="Employment" v={job.employment_type} />
        <Fact k="Salary" v={job.salary_text} />
        <Fact k="Posted (by source)" v={job.posted_at} />
        <Fact k="Source" v={`${sourceName(job.source)}${ws && ws.sources.length > 1 ? ` + ${ws.sources.length - 1} more` : ''}`} />
      </dl>

      <div className="ws-card">
        <h4>Freshness</h4>
        {f ? (
          <>
            <p><strong>{freshnessLabel(f.state)}</strong> — {f.reason}</p>
            <ul className="ws-mini">
              <li>First seen: {when(f.first_seen_at)}</li>
              <li>Last seen in any source: {when(f.last_seen_at)}</li>
              <li>Last verified by its own source: {when(f.last_verified_at)}</li>
              {f.missed_checks > 0 && <li>Missing from {f.missed_checks} full company-board check(s)</li>}
              {f.repost_count > 0 && <li>Reposted {f.repost_count}× (last {when(f.reposted_at)})</li>}
            </ul>
            <label className="ws-inline">
              Correct manually
              <select value={override || f.lifecycle_override || 'auto'} onChange={(e) => void setLifecycle(e.target.value)}>
                <option value="auto">Automatic</option>
                <option value="active">Active</option>
                <option value="expired">Expired</option>
                <option value="closed">Closed</option>
              </select>
            </label>
          </>
        ) : (
          <p className="ws-muted">Loading…</p>
        )}
      </div>

      <div className="ws-card">
        <h4>Job fit</h4>
        {fit?.score != null ? (
          <p><strong>{fit.score}/100</strong> · {readable(fit.label)} · confidence {fit.confidence || '—'}<br /><span className="ws-muted">{fit.summary}</span></p>
        ) : (
          <p className="ws-muted">Not analyzed yet.</p>
        )}
      </div>

      {ws && ws.profile_matches.length > 0 && (
        <div className="ws-card">
          <h4>Found by search profiles</h4>
          <ul className="ws-mini">{ws.profile_matches.map((m) => <li key={m.profile_id}>{m.profile_name} · last {when(m.last_matched_at)}</li>)}</ul>
        </div>
      )}

      <div className="ws-card ws-wide">
        <h4>Your notes</h4>
        <textarea rows={4} value={notes} onChange={(e) => setNotes(e.target.value)} placeholder="Private notes about this opportunity" />
        <div className="ws-row">
          <button className="jobs-secondary" onClick={() => void saveNotes()} disabled={saving || notes === (job.notes ?? '')}>{saving ? 'Saving…' : 'Save notes'}</button>
          {msg && <span className="ws-muted" role="status">{msg}</span>}
        </div>
      </div>

      {ws && ws.related_jobs.length > 0 && (
        <div className="ws-card ws-wide">
          <h4>Related postings (kept separate)</h4>
          <ul className="ws-mini">{ws.related_jobs.map((r) => <li key={r.id}>{readable(r.relation)}: {r.title} — {r.company} via {sourceName(r.source)}</li>)}</ul>
        </div>
      )}

      <div className="ws-row ws-wide">
        {onOpenResumeStudio && <button className="jobs-secondary" onClick={onOpenResumeStudio}>Open in Resume Studio</button>}
        {safeUrl(job.job_url) && <a href={safeUrl(job.job_url)!} target="_blank" rel="noreferrer">Original posting ↗</a>}
        <button className="jobs-danger" onClick={onDelete}>Delete job</button>
      </div>
    </div>
  )
}

function Fact({ k, v }: { k: string; v?: string | null }) {
  return (
    <div>
      <dt>{k}</dt>
      <dd>{v && v.trim() ? v : <span className="ws-muted">Not stated</span>}</dd>
    </div>
  )
}

function List({ title, items }: { title: string; items?: string[] | null }) {
  return (
    <div className="ws-card">
      <h4>{title}</h4>
      {items?.length ? <ul className="ws-mini">{items.map((x, i) => <li key={i}>{x}</li>)}</ul> : <p className="ws-muted">Not stated in the posting</p>}
    </div>
  )
}

function JdView({ jd }: { jd?: JdAnalysis }) {
  if (!jd) return <p className="ws-muted">No JD analysis yet. Run “Analyze fit”.</p>
  const exp = jd.experience
  const years = exp?.min_years != null ? `${exp.min_years}${exp.max_years != null ? `–${exp.max_years}` : '+'} years` : null
  return (
    <div className="ws-grid">
      <dl className="ws-facts ws-wide">
        <Fact k="Title" v={jd.title} />
        <Fact k="Seniority" v={jd.seniority && jd.seniority !== 'unknown' ? readable(jd.seniority) : null} />
        <Fact k="Experience" v={years} />
        <Fact k="Location" v={jd.location} />
        <Fact k="Work mode" v={jd.work_arrangement && jd.work_arrangement !== 'unknown' ? readable(jd.work_arrangement) : null} />
        <Fact k="Employment type" v={jd.employment_type} />
        <Fact k="Salary" v={jd.salary} />
        <Fact k="Domain" v={jd.domains?.join(', ')} />
        <Fact k="Method" v={jd.method === 'ai_assisted' ? 'Rules + local AI (validated)' : 'Rules only'} />
      </dl>
      <List title="Required skills" items={jd.required_skills} />
      <List title="Preferred skills" items={jd.preferred_skills} />
      <List title="Responsibilities" items={jd.responsibilities} />
      <List title="Experience statements" items={exp?.statements} />
      <List title="Education / certifications" items={[...(jd.education ?? []), ...(jd.certifications ?? [])]} />
      {(jd.ambiguities?.length ?? 0) > 0 && <List title="Unclear in the posting" items={jd.ambiguities} />}
      {jd.ai && (jd.ai.rejected?.length ?? 0) > 0 && <List title="AI suggestions rejected (not found in the posting)" items={jd.ai.rejected} />}
    </div>
  )
}

function FitView({ fit }: { fit: FitAnalysis }) {
  return (
    <div className="ws-fit">
      <div className="ws-score">
        <b>{fit.score ?? '—'}</b>
        <span>/ 100 · {readable(fit.label)} · confidence {fit.confidence || '—'} ({fit.assessed_weight ?? 0}% of weight assessable)</span>
      </div>
      {fit.summary && <p>{fit.summary}</p>}
      <h4>Score components</h4>
      <ul className="ws-components">
        {fit.components?.map((c) => (
          <li key={c.key} className={`st-${c.status}`}>
            <div className="ws-row">
              <strong>{c.label}</strong>
              <span className="ws-muted">weight {c.weight}%</span>
              <span className="ws-pill">{c.score != null ? `${c.score}` : 'n/a'}</span>
            </div>
            <i className="ws-bar"><em style={{ width: `${c.score ?? 0}%` }} /></i>
            <small>{STATUS_TEXT[c.status] ?? readable(c.status)}{c.detail ? ` — ${c.detail}` : ''}</small>
          </li>
        ))}
      </ul>
      {(fit.skills?.length ?? 0) > 0 && (
        <>
          <h4>Skills against your evidence</h4>
          <ul className="ws-skills">
            {fit.skills!.map((s) => (
              <li key={`${s.importance}-${s.skill}`} className={`sk-${s.status}`} title={STATUS_TEXT[s.status] ?? s.note}>
                <strong>{s.skill}</strong> <small>{s.importance}</small> · {readable(s.status)}
                {s.evidence.length > 0 && <span className="ws-muted"> — {s.evidence.map((e) => e.label).join('; ')}</span>}
                {s.related.length > 0 && <span className="ws-muted"> (related: {s.related.join(', ')})</span>}
              </li>
            ))}
          </ul>
        </>
      )}
      {(fit.weaknesses?.length ?? 0) > 0 && <List title="Gaps and concerns" items={fit.weaknesses} />}
      {(fit.questions?.length ?? 0) > 0 && <List title="Add evidence to improve accuracy" items={fit.questions} />}
      {fit.disclaimer && <p className="ws-muted">{fit.disclaimer}</p>}
    </div>
  )
}

function SourcesView({ ws }: { ws: Workspace | null }) {
  if (!ws) return <p className="ws-muted">Loading…</p>
  if (!ws.sources.length) return <p className="ws-muted">Added manually — no discovery source.</p>
  return (
    <ul className="ws-list">
      {ws.sources.map((s) => (
        <li key={s.id}>
          <strong>{sourceName(s.source)}</strong> · {SOURCE_MATCH[s.match_reason] ?? readable(s.match_reason)}
          <div className="ws-muted">
            {s.source_job_id && <>ID {s.source_job_id} · </>}posted {s.posted_at ?? 'not stated'} · first seen {when(s.first_seen_at)} · last seen {when(s.last_seen_at)}
          </div>
          <div className="ws-row">
            {safeUrl(s.job_url) && <a href={safeUrl(s.job_url)!} target="_blank" rel="noreferrer">Posting ↗</a>}
            {safeUrl(s.apply_url) && s.apply_url !== s.job_url && <a href={safeUrl(s.apply_url)!} target="_blank" rel="noreferrer">Apply link ↗</a>}
          </div>
        </li>
      ))}
    </ul>
  )
}

function ActivityView({ ws }: { ws: Workspace | null }) {
  if (!ws) return <p className="ws-muted">Loading…</p>
  if (!ws.events.length) return <p className="ws-muted">No activity yet.</p>
  return (
    <ol className="ws-timeline">
      {ws.events.map((e) => (
        <li key={e.id}>
          <time>{when(e.created_at)}</time>
          <strong>{readable(e.event_type)}</strong>
          {e.from_status && e.to_status && e.from_status !== e.to_status && <span> · {readable(e.from_status)} → {readable(e.to_status)}</span>}
          {e.note && <p>{e.note}</p>}
        </li>
      ))}
    </ol>
  )
}
