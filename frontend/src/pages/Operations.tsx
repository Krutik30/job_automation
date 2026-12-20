import { useCallback, useEffect, useState } from 'react'
import { getAiOverview, retryAiTask, updateAiSettings, updateWorker, type AiOverview, type AiTask, type Policy } from '../api/ops'
import { POLICY_LABEL } from '../api/system'
import type { User } from '../api/auth'
import BackendPanel from '../components/BackendPanel'
import AiProvidersPanel from '../components/AiProvidersPanel'
import AiUsagePanel from '../components/AiUsagePanel'
import ConfigurationPanel from '../components/ConfigurationPanel'
import DiscoveryIntelligence from '../components/DiscoveryIntelligence'
import { readable, relative, when } from '../lib/format'
import { href } from '../lib/router'
import HelpLink from '../help/HelpLink'

const POLICIES: Policy[] = ['any_available', 'local_only', 'cloud_only', 'local_preferred', 'cloud_preferred']

/** Operations. Everyone sees the environment (which backend, database and
 *  AI this browser uses). Administrators also get the AI/worker overview and
 *  Configuration (Milestone 5.1). No credentials are ever shown. */
export default function Operations({ user }: { user: User }) {
  const [tab, setTab] = useState<'overview' | 'config' | 'usage' | 'discovery'>('overview')
  if (user.role !== 'admin') {
    return (
      <div className="page">
        <header className="page-head">
          <div>
            <h1>Operations</h1>
            <p className="muted">AI workers and configuration are managed by an administrator.</p>
          </div>
        </header>
        <p>The backend this browser uses, how AI runs on it and the deployment profile are under <a href={href('system')}>System configuration</a>.</p>
        <h2>Discovery intelligence</h2>
        <DiscoveryIntelligence isAdmin={false} />
      </div>
    )
  }
  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>Operations</h1>
          <p className="muted">Environment, AI workers, the analysis queue and configuration for this backend. <HelpLink article="ai-gateway">AI gateway</HelpLink></p>
        </div>
      </header>
      <div className="tabs" role="tablist" aria-label="Operations sections">
        <button role="tab" aria-selected={tab === 'overview'} className={`tab ${tab === 'overview' ? 'active' : ''}`} onClick={() => setTab('overview')}>Overview</button>
        <button role="tab" aria-selected={tab === 'config'} className={`tab ${tab === 'config' ? 'active' : ''}`} onClick={() => setTab('config')}>Configuration</button>
        <button role="tab" aria-selected={tab === 'usage'} className={`tab ${tab === 'usage' ? 'active' : ''}`} onClick={() => setTab('usage')}>AI usage</button>
        <button role="tab" aria-selected={tab === 'discovery'} className={`tab ${tab === 'discovery' ? 'active' : ''}`} onClick={() => setTab('discovery')}>Discovery intelligence</button>
      </div>
      {tab === 'overview' && <AiOverviewView />}
      {tab === 'usage' && <AiUsagePanel />}
      {tab === 'discovery' && <DiscoveryIntelligence isAdmin />}
      {tab === 'config' && (
        <>
          <p className="muted small">Backend connection, deployment profile and live diagnostics: <a href={href('system')}>System configuration</a>.</p>
          <ConfigurationPanel />
          <AiProvidersPanel />
        </>
      )}
    </div>
  )
}

function AiOverviewView() {
  const [data, setData] = useState<AiOverview | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState('')

  const load = useCallback(async () => {
    try {
      setData(await getAiOverview())
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load AI operations')
    }
  }, [])
  useEffect(() => {
    void load()
    const t = setInterval(() => void load(), 10_000)
    return () => clearInterval(t)
  }, [load])

  async function act(name: string, fn: () => Promise<unknown>) {
    setBusy(name)
    setError('')
    try {
      await fn()
      await load()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Action failed')
    } finally {
      setBusy('')
    }
  }

  const s = data?.settings
  return (
    <div>
      <p className="muted">AI workers and the analysis queue. Discovery, rules scoring, jobs, resumes and applications keep working when no worker is online.</p>
      <BackendPanel />
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
      {!data ? (
        <p className="muted">Loading…</p>
      ) : (
        <>
          <div className="stat-row">
            <div className="stat"><strong>{data.ai_available ? 'Available' : data.ai_configured ? 'Waiting' : 'Off'}</strong><span>AI ({data.execution === 'workers' ? 'remote workers' : 'direct Ollama'})</span></div>
            <div className="stat"><strong>{data.analyses_waiting}</strong><span>Job analyses waiting</span></div>
            <div className="stat"><strong>{data.counts.pending} / {data.counts.running}</strong><span>AI tasks pending / running</span></div>
            <div className="stat"><strong>{data.counts.completed_24h} / {data.counts.failed_24h}</strong><span>Completed / failed (24 h)</span></div>
          </div>

          <section className="review-card">
            <h3>Processing</h3>
            {data.execution === 'direct' ? (
              <p className="muted">This backend calls Ollama directly (<code>AI_EXECUTION=direct</code>). Switch AI execution to workers under Configuration to use Oracle / Windows workers.</p>
            ) : (
              <div className="ops-controls">
                <button className={`btn ${s?.paused ? 'btn-primary' : 'btn-secondary'}`} disabled={busy === 'pause'} onClick={() => void act('pause', () => updateAiSettings({ paused: !s?.paused }))}>
                  {s?.paused ? 'Resume AI processing' : 'Pause AI processing'}
                </button>
                <label>
                  AI execution preference (this backend)
                  <select value={s?.policy} disabled={busy === 'policy'} onChange={(e) => void act('policy', () => updateAiSettings({ default_policy: e.target.value }))}>
                    {POLICIES.map((p) => <option key={p} value={p}>{POLICY_LABEL[p]}</option>)}
                  </select>
                </label>
                <label>
                  Preferred worker
                  <select value={s?.preferred_worker ?? ''} disabled={busy === 'pref'} onChange={(e) => void act('pref', () => updateAiSettings({ preferred_worker: e.target.value }))}>
                    <option value="">None</option>
                    {data.workers.map((w) => <option key={w.id} value={w.id}>{w.id}</option>)}
                  </select>
                </label>
                <p className="muted small">Applies to new tasks; queued tasks keep the policy they were created with. Timeout {s?.timeout_secs}s · up to {s?.max_attempts} attempts.</p>
              </div>
            )}
          </section>

          <section className="review-card">
            <h3>Workers</h3>
            {data.workers.length === 0 && data.configured_not_seen.length === 0 && <p className="muted">No workers yet. Add one under Configuration → Worker credentials, or in AI_WORKERS on the backend.</p>}
            <div className="worker-grid">
              {data.workers.map((w) => (
                <article key={w.id} className={`worker-card ${w.online ? 'is-online' : ''}`}>
                  <header>
                    <strong>{w.id}</strong>
                    <span className={`tag ${w.online ? 'tag-recent' : ''}`}>{!w.enabled ? 'Disabled' : w.online ? 'Online' : 'Offline'}</span>
                  </header>
                  <p className="muted small">{w.kind === 'cloud' ? 'Oracle Cloud' : 'Local PC'} · heartbeat {relative(w.last_heartbeat_at) || 'never'} · worker {w.worker_version ?? '—'}</p>
                  {w.capabilities?.label && <p className="small"><strong>{w.capabilities.label}</strong></p>}
                  <p className="muted small">
                    {[w.capabilities?.profile, w.capabilities?.gpu === true ? 'GPU' : w.capabilities?.gpu === false ? 'CPU only' : null,
                      w.capabilities?.cpus ? `${w.capabilities.cpus} CPU threads` : null, w.capabilities?.platform].filter(Boolean).join(' · ') || 'No hardware details advertised'}
                  </p>
                  <p className="small">Models: {w.models.length ? w.models.join(', ') : '—'}</p>
                  <p className="small">Accepts: {w.task_types?.length ? w.task_types.map(readable).join(', ') : 'all AI tasks'}</p>
                  <p className="small">
                    Running {w.running}/{w.max_concurrent}
                    {w.current_task ? ` · ${readable(w.current_task.purpose)} since ${relative(w.current_task.claimed_at)}` : ''}
                    {' '}· done {w.tasks_completed} · failed {w.tasks_failed}
                  </p>
                  <p className="muted small">
                    Last 24 h: {w.completed_24h ?? 0} completed, {w.failed_24h ?? 0} failed
                    {w.avg_seconds_24h != null ? ` · ${Math.round(w.avg_seconds_24h)} s per task on average` : ''}
                  </p>
                  {w.status_message && <p className="small pipe-error">{w.status_message}</p>}
                  <div className="row">
                    <button className="btn btn-secondary btn-sm" disabled={busy === w.id} onClick={() => void act(w.id, () => updateWorker(w.id, { enabled: !w.enabled }))}>
                      {w.enabled ? 'Disable' : 'Enable'}
                    </button>
                    <label className="small">
                      Max at once{' '}
                      <select value={w.max_concurrent} onChange={(e) => void act(w.id, () => updateWorker(w.id, { max_concurrent: Number(e.target.value) }))}>
                        {[1, 2, 3, 4].map((n) => <option key={n} value={n}>{n}</option>)}
                      </select>
                    </label>
                  </div>
                </article>
              ))}
              {data.configured_not_seen.map((id) => (
                <article key={id} className="worker-card">
                  <header><strong>{id}</strong><span className="tag">Never connected</span></header>
                  <p className="muted small">Configured on the backend; start the worker on that machine.</p>
                </article>
              ))}
            </div>
          </section>

          <TaskTable title="Failed tasks" tasks={data.failed} busy={busy} onRetry={(t) => void act(`retry-${t.id}`, () => retryAiTask(t.id))} />
          <TaskTable title="Recent AI tasks" tasks={data.recent} />
        </>
      )}
    </div>
  )
}

function TaskTable({ title, tasks, busy, onRetry }: { title: string; tasks: AiTask[]; busy?: string; onRetry?: (t: AiTask) => void }) {
  return (
    <section className="review-card">
      <h3>{title}</h3>
      {tasks.length === 0 ? (
        <p className="muted">None.</p>
      ) : (
        <div className="table-scroll">
          <table className="ops-table">
            <thead>
              <tr><th>Created</th><th>Purpose</th><th>Status</th><th>Worker</th><th>Attempts</th><th>Model</th><th>Error</th>{onRetry && <th />}</tr>
            </thead>
            <tbody>
              {tasks.map((t) => (
                <tr key={t.id}>
                  <td title={when(t.created_at)}>{relative(t.created_at)}</td>
                  <td>{readable(t.purpose)}</td>
                  <td>{readable(t.status)}</td>
                  <td>{t.worker_id ?? '—'}</td>
                  <td>{t.attempts}/{t.max_attempts}</td>
                  <td>{t.model ?? '—'}</td>
                  <td className="small">{t.error ?? ''}</td>
                  {onRetry && (
                    <td>
                      {t.job_id ? <button className="btn btn-ghost btn-sm" disabled={busy === `retry-${t.id}`} onClick={() => onRetry(t)}>Retry analysis</button> : <span className="muted small">Repeat the action</span>}
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  )
}
