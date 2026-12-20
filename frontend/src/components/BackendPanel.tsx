import { useEffect, useState, type FormEvent } from 'react'
import {
  ACTIVE_BACKEND,
  addBackend,
  BACKENDS,
  defaultBackendId,
  editBackend,
  isLoopback,
  probeBackend,
  removeBackend,
  setDefaultBackend,
  switchBackend,
  type BackendConfig,
  type Probe,
} from '../api/config'
import { getSystemInfo, POLICY_LABEL, type SystemInfo } from '../api/system'

/** Active backend, its database and its AI workers, plus environment
 *  management: switch, test, add/edit/remove browser-local backends and
 *  choose this browser's default. AI routing belongs to each backend and is
 *  not changed by switching. Only names and URLs are stored here. */
export default function BackendPanel() {
  const [info, setInfo] = useState<SystemInfo | null>(null)
  const [infoError, setInfoError] = useState('')
  const [probes, setProbes] = useState<Record<string, Probe | 'checking'>>({})
  const [defaultId, setDefaultId] = useState(defaultBackendId())
  const [editing, setEditing] = useState<BackendConfig | 'new' | null>(null)

  function test(b: BackendConfig) {
    setProbes((prev) => ({ ...prev, [b.id]: 'checking' }))
    void probeBackend(b).then((p) => setProbes((prev) => ({ ...prev, [b.id]: p })))
  }

  useEffect(() => {
    let alive = true
    getSystemInfo()
      .then((i) => alive && setInfo(i))
      .catch((e) => alive && setInfoError(e instanceof Error ? e.message : 'Unavailable'))
    setProbes(Object.fromEntries(BACKENDS.map((b) => [b.id, 'checking' as const])))
    for (const b of BACKENDS) {
      void probeBackend(b).then((p) => alive && setProbes((prev) => ({ ...prev, [b.id]: p })))
    }
    return () => {
      alive = false
    }
  }, [])

  function choose(id: string, name: string) {
    const message =
      `Switch to ${name}?\n\nEach backend has its own separate database. Nothing is copied, merged or migrated — ` +
      `you will see ${name}'s jobs, profile and applications. Each backend has its own accounts: sign in there separately.`
    if (window.confirm(message)) switchBackend(id)
  }

  const workersOnline = info?.workers.filter((w) => w.online) ?? []
  return (
    <section className="review-card backend-panel">
      <h3>Environment</h3>
      <dl className="info-list">
        <div><dt>Backend</dt><dd><strong>{ACTIVE_BACKEND.name}</strong> <span className="muted small">{ACTIVE_BACKEND.url || 'same origin'}</span></dd></div>
        <div><dt>Deployment</dt><dd>{info ? `${info.deployment} · ${info.deployment_profile?.label ?? 'no profile'} · v${info.version}` : infoError || 'Loading…'}</dd></div>
        <div>
          <dt>Database</dt>
          <dd>
            {info
              ? <>{info.database.label} · <code>{info.database.name}</code> · {info.database.location === 'local' ? 'on the backend server' : 'remote'}{info.database.database_id ? <> · id <code>{info.database.database_id.slice(0, 8)}</code></> : null}</>
              : '—'}
          </dd>
        </div>
        <div>
          <dt>AI</dt>
          <dd>
            {info?.ai_execution_enabled === false
              ? 'Disabled on this server (AI_EXECUTION_ENABLED=false): rules-only results'
              : info
              ? info.ai_execution === 'direct'
                ? `Direct Ollama on this backend${info.ollama_model ? ` (${info.ollama_model})` : ' — not configured'}`
                : `${POLICY_LABEL[info.ai_policy] ?? info.ai_policy} · ${workersOnline.length ? workersOnline.map((w) => `${w.id} (${w.kind === 'cloud' ? 'cloud' : 'local'})`).join(', ') : 'no worker online — AI work waits'}`
              : '—'}
          </dd>
        </div>
      </dl>

      {(
        <>
          <h4>Backends</h4>
          <ul className="backend-list">
            {BACKENDS.map((b) => {
              const p = probes[b.id]
              const active = b.id === ACTIVE_BACKEND.id
              const reachable = p !== 'checking' && p?.ok
              return (
                <li key={b.id} className={active ? 'is-active' : ''}>
                  <div>
                    <strong>{b.name}</strong> <span className="muted small">{b.url || 'same origin'}</span>
                    <div className="small">
                      {p === 'checking' || !p ? <span className="muted">Checking…</span>
                        : p.ok ? <span className="ok-text">Reachable · {p.deployment ?? 'backend'}{p.version ? ` v${p.version}` : ''}</span>
                        : <span className="pipe-error">{p.error}</span>}
                    </div>
                    {isLoopback(b.url) && b.url && <div className="muted small">Local backend: only usable from the computer it runs on (not from a phone).</div>}
                  </div>
                  <div className="row">
                    {active ? <span className="tag tag-new">Active</span> : (
                      <button className="btn btn-secondary btn-sm" disabled={!reachable} onClick={() => choose(b.id, b.name)}>Switch</button>
                    )}
                    {defaultId === b.id ? <span className="tag">Default</span> : (
                      <button className="btn btn-ghost btn-sm" onClick={() => { setDefaultBackend(b.id); setDefaultId(b.id) }}>Make default</button>
                    )}
                    <button className="btn btn-ghost btn-sm" onClick={() => test(b)}>Test</button>
                    {b.custom && <button className="btn btn-ghost btn-sm" onClick={() => setEditing(b)}>Edit</button>}
                    {b.custom && !active && (
                      <button className="btn btn-ghost btn-sm" onClick={() => window.confirm(`Remove ${b.name} from this browser? The backend and its data are not affected.`) && removeBackend(b.id)}>Remove</button>
                    )}
                  </div>
                </li>
              )
            })}
          </ul>
          {editing ? (
            <BackendForm initial={editing === 'new' ? null : editing} onClose={() => setEditing(null)} />
          ) : (
            <button className="btn btn-secondary btn-sm" onClick={() => setEditing('new')}>Add backend</button>
          )}
          <p className="muted small">
            Switching changes only which backend this browser uses. Each backend keeps its own database, accounts and AI worker settings.
            Backends added here are remembered in this browser only; the backend must list this site in <code>CORS_ALLOWED_ORIGINS</code>.
          </p>
        </>
      )}
    </section>
  )
}

function BackendForm({ initial, onClose }: { initial: BackendConfig | null; onClose: () => void }) {
  const [name, setName] = useState(initial?.name ?? '')
  const [url, setUrl] = useState(initial?.url ?? '')
  const [error, setError] = useState('')
  const [probe, setProbe] = useState<Probe | 'checking' | null>(null)
  function submit(e: FormEvent) {
    e.preventDefault()
    const input = { name, url }
    const err = initial ? editBackend(initial.id, input) : addBackend(input)
    if (err) setError(err)
  }
  return (
    <form className="form-grid" onSubmit={submit}>
      <label className="field"><span>Name</span><input value={name} onChange={(e) => setName(e.target.value)} maxLength={60} placeholder="Oracle Cloud" required /></label>
      <label className="field"><span>URL (origin, without /api/v1)</span><input value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://api.example.com" required /></label>
      {error && <p className="pipe-error" role="alert">{error}</p>}
      {probe && <p className="small">{probe === 'checking' ? 'Checking…' : probe.ok ? <span className="ok-text">Reachable · {probe.deployment ?? 'backend'}</span> : <span className="pipe-error">{probe.error}</span>}</p>}
      <div className="row">
        <button className="btn btn-primary btn-sm">{initial ? 'Save' : 'Add'}</button>
        <button type="button" className="btn btn-ghost btn-sm" disabled={!url.trim()} onClick={() => { setProbe('checking'); void probeBackend({ id: 'probe', name, url: url.trim().replace(/\/+$/, '') }).then(setProbe) }}>Test connection</button>
        <button type="button" className="btn btn-ghost btn-sm" onClick={onClose}>Cancel</button>
      </div>
    </form>
  )
}
