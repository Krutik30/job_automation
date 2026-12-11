import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { provisionWorker, revokeWorker, updateAiSettings, type Policy } from '../api/ops'
import { getConfig, setSetting, type ConfigResponse, type Setting } from '../api/settings'
import { POLICY_LABEL } from '../api/system'
import { relative } from '../lib/format'

const POLICIES: Policy[] = ['any_available', 'local_only', 'cloud_only', 'local_preferred', 'cloud_preferred']

const GROUPS: Array<{ id: Setting['group']; title: string; intro: string }> = [
  { id: 'ai', title: 'AI', intro: 'Where model calls run and how long they may take. AI_EXECUTION decides direct Ollama vs workers; the routing policy (below) only applies in workers mode.' },
  { id: 'discovery', title: 'Discovery', intro: 'Automatic job discovery for every user (times are India Standard Time).' },
  { id: 'applications', title: 'Applications', intro: 'Instance defaults. Each user can override them in Account.' },
  { id: 'sources', title: 'Job source credentials', intro: 'Server-side API keys. Values are never shown; set them in the backend environment.' },
  { id: 'security', title: 'Security', intro: 'Sessions, cookies and allowed origins. Environment only.' },
  { id: 'infrastructure', title: 'Infrastructure', intro: 'Provisioning settings. Change them in the backend environment and restart.' },
]

const SOURCE_LABEL: Record<Setting['source'], string> = {
  ui: 'Set here',
  environment: 'Environment',
  default: 'Default',
  unset: 'Not set',
}

/**
 * Operations → Configuration (admin). Every setting shows its effective
 * value, where it comes from, whether it can be changed here and whether a
 * change needs a restart. Secrets are never displayed. Changes are
 * validated by the backend.
 */
export default function ConfigurationPanel() {
  const [data, setData] = useState<ConfigResponse | null>(null)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [busy, setBusy] = useState('')

  const load = useCallback(async () => {
    try {
      setData(await getConfig())
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load configuration')
    }
  }, [])
  useEffect(() => {
    void load()
  }, [load])

  async function act(name: string, fn: () => Promise<unknown>, done?: string) {
    setBusy(name)
    setError('')
    setNotice('')
    try {
      await fn()
      if (done) setNotice(done)
      await load()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Change rejected')
    } finally {
      setBusy('')
    }
  }

  if (!data) return error ? <div className="alert alert-error" role="alert"><p>{error}</p></div> : <p className="muted">Loading configuration…</p>
  const workersMode = data.settings.find((s) => s.key === 'AI_EXECUTION')?.value === 'workers'

  return (
    <>
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
      {notice && <div className="alert alert-success" role="status"><p>{notice}</p></div>}

      {GROUPS.map((g) => {
        const items = data.settings.filter((s) => s.group === g.id)
        if (!items.length) return null
        return (
          <section key={g.id} className="review-card">
            <h3>{g.title}</h3>
            <p className="muted small">{g.intro}</p>
            <ul className="config-list">
              {items.map((s) => (
                <SettingRow
                  key={s.key}
                  setting={s}
                  busy={busy === s.key}
                  onSave={(v) => void act(s.key, () => setSetting(s.key, v), `${s.label} saved. It applies now on this backend and within 30 seconds on other instances.`)}
                />
              ))}
            </ul>
            {g.id === 'ai' && (
              <RoutingCard data={data} workersMode={workersMode} busy={busy} act={act} />
            )}
            {g.id === 'sources' && <Providers data={data} />}
          </section>
        )
      })}

      <WorkersCard data={data} busy={busy} act={act} />

      <section className="review-card">
        <h3>System</h3>
        <dl className="info-list">
          <div><dt>Deployment</dt><dd>{data.system.deployment} · {data.system.environment} · v{data.system.version}</dd></div>
          <div><dt>Database</dt><dd>{data.system.database.label} · <code>{data.system.database.name}</code> · migration {data.system.database.latest_migration ?? '—'}</dd></div>
          <div><dt>AI</dt><dd>{data.system.ai_execution === 'workers' ? 'Workers' : 'Direct Ollama'} · {data.system.ai_available ? 'available' : 'not available'}{data.system.ollama_model ? ` · ${data.system.ollama_model}` : ''}</dd></div>
        </dl>
        <p className="muted small">Read-only. PostgreSQL and Ollama stay private to the server; their addresses and credentials are never shown.</p>
      </section>
    </>
  )
}

function SettingRow({ setting: s, busy, onSave }: { setting: Setting; busy: boolean; onSave: (v: string | null) => void }) {
  const [draft, setDraft] = useState(s.value ?? '')
  useEffect(() => setDraft(s.value ?? ''), [s.value])
  const changed = draft !== (s.value ?? '')

  let control: ReactNode = null
  if (s.editable) {
    const k = s.kind
    if (k.type === 'bool') {
      control = (
        <select value={draft} disabled={busy} onChange={(e) => onSave(e.target.value)} aria-label={s.label}>
          <option value="true">On</option>
          <option value="false">Off</option>
        </select>
      )
    } else if (k.type === 'choice') {
      control = (
        <select value={draft} disabled={busy} onChange={(e) => onSave(e.target.value)} aria-label={s.label}>
          {!k.options.includes(draft) && <option value={draft}>{draft || '—'}</option>}
          {k.options.map((o) => <option key={o} value={o}>{o}</option>)}
        </select>
      )
    } else {
      control = (
        <span className="row">
          <input
            aria-label={s.label}
            type={k.type === 'int' ? 'number' : 'text'}
            min={k.type === 'int' ? k.min : undefined}
            max={k.type === 'int' ? k.max : undefined}
            maxLength={k.type === 'text' ? k.max : undefined}
            placeholder={k.type === 'times' ? '07:00,19:00' : undefined}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
          />
          <button className="btn btn-secondary btn-sm" disabled={busy || !changed} onClick={() => onSave(draft.trim())}>Save</button>
        </span>
      )
    }
  }

  return (
    <li className="config-row">
      <div>
        <strong>{s.label}</strong> <code className="small">{s.key}</code>
        <div className="muted small">{s.description}</div>
        <div className="small">
          <span className="tag">{SOURCE_LABEL[s.source]}</span>{' '}
          {s.editable ? <span className="tag tag-new">Editable here</span> : <span className="tag">Environment only</span>}{' '}
          {s.restart_required && <span className="tag">Restart required</span>}{' '}
          {s.secret && <span className="tag">Secret — never shown</span>}
        </div>
      </div>
      <div className="config-value">
        {control ?? <span>{s.value ?? <span className="muted">not set</span>}</span>}
        {s.editable && s.source === 'ui' && (
          <button className="btn btn-ghost btn-sm" disabled={busy} onClick={() => onSave(null)} title="Remove the override; the environment or default applies again">
            Use environment
          </button>
        )}
      </div>
    </li>
  )
}

type Act = (name: string, fn: () => Promise<unknown>, done?: string) => Promise<void>

function RoutingCard({ data, workersMode, busy, act }: { data: ConfigResponse; workersMode: boolean; busy: string; act: Act }) {
  const s = data.ai
  const [model, setModel] = useState(s.preferred_model ?? '')
  useEffect(() => setModel(s.preferred_model ?? ''), [s.preferred_model])
  return (
    <div className="config-sub">
      <h4>Routing (AI_ROUTING_POLICY)</h4>
      {!workersMode && <p className="muted small">Not used while AI_EXECUTION is direct: this backend calls Ollama itself.</p>}
      <div className="ops-controls">
        <button className={`btn ${s.paused ? 'btn-primary' : 'btn-secondary'}`} disabled={busy === 'pause'} onClick={() => void act('pause', () => updateAiSettings({ paused: !s.paused }))}>
          {s.paused ? 'Resume AI processing' : 'Pause AI processing'}
        </button>
        <label>
          Routing policy
          <select value={s.policy} disabled={busy === 'policy'} onChange={(e) => void act('policy', () => updateAiSettings({ default_policy: e.target.value }))}>
            {POLICIES.map((p) => <option key={p} value={p}>{POLICY_LABEL[p] ?? p}</option>)}
          </select>
        </label>
        <label>
          Preferred worker
          <select value={s.preferred_worker ?? ''} disabled={busy === 'pref'} onChange={(e) => void act('pref', () => updateAiSettings({ preferred_worker: e.target.value }))}>
            <option value="">None</option>
            {data.workers.workers.map((w) => <option key={w.id} value={w.id}>{w.id}</option>)}
          </select>
        </label>
        <label>
          Preferred model
          <span className="row">
            <input value={model} onChange={(e) => setModel(e.target.value)} maxLength={100} placeholder="model as in ollama list" />
            <button className="btn btn-secondary btn-sm" disabled={busy === 'model' || model === (s.preferred_model ?? '')} onClick={() => void act('model', () => updateAiSettings({ preferred_model: model.trim() }))}>Save</button>
          </span>
        </label>
      </div>
      <p className="muted small">Applies to new tasks. Timeout {s.timeout_secs}s · up to {s.max_attempts} attempts. Allowed workers: {s.allowed_workers.length ? s.allowed_workers.join(', ') : 'all'}.</p>
    </div>
  )
}

function Providers({ data }: { data: ConfigResponse }) {
  return (
    <ul className="config-list">
      {data.providers.map((p) => (
        <li key={p.id} className="config-row">
          <div>
            <strong>{p.name}</strong>
            <div className="muted small">
              {p.status === 'credentials_required' ? `Set ${p.required_env.join(' and ')} in the backend environment.` : p.last_error ? p.last_error : p.last_success_at ? `Last success ${relative(p.last_success_at)}` : 'Not synced yet'}
            </div>
          </div>
          <span className={`tag ${p.status === 'live' ? 'tag-new' : ''}`}>{p.status.replace('_', ' ')}</span>
        </li>
      ))}
    </ul>
  )
}

function WorkersCard({ data, busy, act }: { data: ConfigResponse; busy: string; act: Act }) {
  const [id, setId] = useState('')
  const [kind, setKind] = useState<'cloud' | 'local'>('local')
  const [secret, setSecret] = useState<{ id: string; secret: string } | null>(null)
  const workers = data.workers.workers

  async function provision(workerId: string, workerKind: 'cloud' | 'local', rekey: boolean) {
    if (rekey && !window.confirm(`Create a new secret for ${workerId}? The old secret stops working immediately.`)) return
    await act(`prov-${workerId}`, async () => {
      const r = await provisionWorker(workerId, workerKind)
      setSecret({ id: r.id, secret: r.secret })
      setId('')
    })
  }

  return (
    <section className="review-card">
      <h3>Worker credentials</h3>
      <p className="muted small">
        Workers authenticate with their own id and secret, never with a user account. Only a hash of each secret is stored;
        a new secret is shown once. Workers listed in <code>AI_WORKERS</code> are managed in the backend environment.
      </p>
      {secret && (
        <div className="alert alert-success" role="status">
          <p><strong>Secret for {secret.id}</strong> — copy it into that worker's <code>worker.env</code> as <code>WORKER_SECRET</code> now. It will not be shown again.</p>
          <p><code className="secret-once">{secret.secret}</code></p>
          <div className="row">
            <button className="btn btn-secondary btn-sm" onClick={() => void navigator.clipboard?.writeText(secret.secret)}>Copy</button>
            <button className="btn btn-ghost btn-sm" onClick={() => setSecret(null)}>I saved it</button>
          </div>
        </div>
      )}
      <ul className="config-list">
        {workers.map((w) => (
          <li key={w.id} className="config-row">
            <div>
              <strong>{w.id}</strong> <span className="muted small">{w.kind}</span>
              <div className="small">
                <span className="tag">{w.credential === 'provisioned' ? 'Provisioned here' : w.credential === 'revoked' ? 'Revoked' : 'AI_WORKERS (environment)'}</span>{' '}
                <span className="muted">{w.online ? 'online' : `last seen ${relative(w.last_heartbeat_at) || 'never'}`}</span>
              </div>
            </div>
            <div className="row">
              {w.credential !== 'env' && (
                <button className="btn btn-secondary btn-sm" disabled={busy === `prov-${w.id}`} onClick={() => void provision(w.id, w.kind, w.credential === 'provisioned')}>
                  {w.credential === 'revoked' ? 'Issue new secret' : 'Rotate secret'}
                </button>
              )}
              {w.credential === 'provisioned' && (
                <button
                  className="btn btn-ghost btn-sm"
                  disabled={busy === `rev-${w.id}`}
                  onClick={() => window.confirm(`Revoke ${w.id}? It is disabled and its running tasks go back to the queue.`) && void act(`rev-${w.id}`, () => revokeWorker(w.id), 'Worker credential revoked.')}
                >
                  Revoke
                </button>
              )}
            </div>
          </li>
        ))}
      </ul>
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault()
          void provision(id.trim(), kind, false)
        }}
      >
        <input aria-label="New worker id" placeholder="worker id, e.g. windows-pc" value={id} onChange={(e) => setId(e.target.value)} maxLength={64} pattern="[A-Za-z0-9_\-]{1,64}" required />
        <select aria-label="Worker kind" value={kind} onChange={(e) => setKind(e.target.value as 'cloud' | 'local')}>
          <option value="local">Local PC</option>
          <option value="cloud">Cloud</option>
        </select>
        <button className="btn btn-primary btn-sm" disabled={!id.trim() || busy.startsWith('prov-')}>Add worker</button>
      </form>
    </section>
  )
}
