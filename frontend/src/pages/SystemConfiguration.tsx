import { useCallback, useEffect, useState, type MouseEvent, type ReactNode } from 'react'
import type { User } from '../api/auth'
import { ACTIVE_BACKEND, API_BASE, isLoopback } from '../api/config'
import { getDiagnostics, getSystemInfo, getVectorStatus, POLICY_LABEL, type Diagnostics, type Measured, type ProfileId, type SystemInfo, type VectorStatus } from '../api/system'
import BackendPanel from '../components/BackendPanel'
import HelpLink from '../help/HelpLink'
import { href } from '../lib/router'
import { relative, when } from '../lib/format'
import './SystemConfiguration.css'

/** What each deployment profile does. Mirrors backend/src/config/deployment.rs. */
const PROFILES: Array<{ id: ProfileId; label: string; runs: string; ai: string; limits: string }> = [
  { id: 'local_development', label: 'Local Development', runs: 'Backend, PostgreSQL and optionally Ollama on your computer.', ai: 'Local Ollama (direct), workers or online providers, as configured.', limits: 'Only reachable from that computer (not from a phone).' },
  { id: 'cloud_lightweight', label: 'Cloud Lightweight', runs: 'API, PostgreSQL, discovery and scheduled tasks on a small server (about 2 GB RAM).', ai: 'Off (AI_EXECUTION_ENABLED=false). No Ollama, no models, no AI calls.', limits: 'AI features use their rules-only or manual path.' },
  { id: 'cloud_external_ai', label: 'Cloud with External AI', runs: 'Same small server, no local models.', ai: 'Online providers only, when an administrator enabled them and you consented, within budgets.', limits: 'Your data goes to a provider only with your consent.' },
  { id: 'portable_compute', label: 'Portable Compute', runs: 'Server without models; AI calls are queued for compute nodes.', ai: 'Authenticated compute nodes (for example a laptop) that connect outbound to the server.', limits: 'AI work waits while no node is online; everything else keeps working.' },
]

const bytes = (n?: number | null) => (n == null ? null : n >= 1 << 30 ? `${(n / (1 << 30)).toFixed(1)} GB` : `${Math.round(n / (1 << 20))} MB`)

/** A live measurement: labelled so it is never mistaken for configuration. */
function M<T>({ m, show }: { m: Measured<T> | null | undefined; show?: (v: T) => ReactNode }) {
  if (!m) return <span className="muted">Not available on this server</span>
  return <>{show ? show(m.value) : String(m.value)} <span className="sys-badge sys-measured" title="Read from the running server just now">measured</span></>
}
const Configured = () => <span className="sys-badge" title="A configured value, not a measurement">configured</span>

/**
 * System configuration: backend connection, AI execution, deployment
 * profile, diagnostics and where each kind of setting lives. Everyone sees
 * what applies to them; live diagnostics are for administrators. Nothing
 * here changes server-wide settings: those stay in Operations →
 * Configuration (admin) or the backend environment.
 */
export default function SystemConfiguration({ user }: { user: User }) {
  const [info, setInfo] = useState<SystemInfo | null>(null)
  const [error, setError] = useState('')
  useEffect(() => {
    getSystemInfo().then(setInfo).catch((e) => setError(e instanceof Error ? e.message : 'Could not load system information'))
  }, [])
  const isAdmin = user.role === 'admin'

  return (
    <div className="page system-config">
      <header className="page-head">
        <div>
          <h1>System configuration</h1>
          <p className="muted">Which backend this browser uses, where AI may run, and how this server is deployed. <HelpLink article="backend-and-deployment">How this works</HelpLink></p>
        </div>
      </header>
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}

      <nav className="sys-jump" aria-label="Sections">
        <a href="#sys-backend" onClick={jump}>1. Backend connection</a>
        <a href="#sys-ai" onClick={jump}>2. AI execution</a>
        <a href="#sys-intelligence" onClick={jump}>Intelligence and vectors</a>
        <a href="#sys-profile" onClick={jump}>3. Deployment profile</a>
        <a href="#sys-diagnostics" onClick={jump}>4. Diagnostics</a>
        <a href="#sys-persistence" onClick={jump}>5. Where settings live</a>
      </nav>

      <section id="sys-backend" className="sys-section">
        <h2>1. Backend connection</h2>
        <p className="muted">
          This browser talks to <strong>{ACTIVE_BACKEND.name}</strong> ({isLoopback(ACTIVE_BACKEND.url) ? 'a local backend on this computer' : 'a remote backend'}) at <code>{API_BASE}</code>.
          The list comes from the frontend build (<code>VITE_BACKENDS</code> / <code>VITE_API_BASE_URL</code>) plus backends you added in this browser.
          <strong> Switching backend never changes AI settings</strong>: each backend has its own database, accounts and AI configuration.
        </p>
        <BackendPanel />
      </section>

      <section id="sys-ai" className="sys-section">
        <h2>2. AI execution <span className="muted small">on {ACTIVE_BACKEND.name}</span></h2>
        {!info ? <p className="muted">Loading…</p> : <AiExecution info={info} isAdmin={isAdmin} />}
      </section>

      <section id="sys-intelligence" className="sys-section">
        <h2>Intelligence and vectors</h2>
        {info && <IntelligenceMode info={info} />}
        <VectorSection />
      </section>

      <section id="sys-profile" className="sys-section">
        <h2>3. Deployment profile</h2>
        {info && (
          <p>
            Active: <strong>{info.deployment_profile?.label ?? 'Not reported by this backend'}</strong> <Configured /> {info.deployment_profile && <>— {info.deployment_profile.summary}</>}
          </p>
        )}
        <div className="table-scroll">
          <table className="ops-table sys-profiles">
            <thead><tr><th>Profile</th><th>What runs on the server</th><th>AI</th><th>Limitations</th></tr></thead>
            <tbody>
              {PROFILES.map((p) => (
                <tr key={p.id} className={info?.deployment_profile?.id === p.id ? 'is-active' : ''}>
                  <td><strong>{p.label}</strong>{info?.deployment_profile?.id === p.id && <> <span className="tag tag-new">Active</span></>}<div className="muted small"><code>{p.id}</code></div></td>
                  <td>{p.runs}</td><td>{p.ai}</td><td>{p.limits}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <p className="muted small">The profile is set by the server administrator with <code>DEPLOYMENT_PROFILE</code> and only supplies defaults; explicit variables win. It cannot be changed from the browser.</p>
      </section>

      <section id="sys-diagnostics" className="sys-section">
        <h2>4. Diagnostics</h2>
        {isAdmin ? <DiagnosticsView /> : (
          <p className="muted">Live server diagnostics are shown to administrators only. The reachability check under <em>Backend connection</em> works for everyone.</p>
        )}
      </section>

      <section id="sys-persistence" className="sys-section">
        <h2>5. Where settings live</h2>
        <div className="table-scroll">
          <table className="ops-table">
            <thead><tr><th>Kind</th><th>Stored in</th><th>Who changes it</th></tr></thead>
            <tbody>
              <tr><td>Frontend connection (which backend)</td><td>Frontend build (<code>VITE_BACKENDS</code>) and this browser's storage (names and URLs only)</td><td>You, in this browser</td></tr>
              <tr><td>Backend environment (database, profile, AI switch, secrets)</td><td>Server environment file, read at start</td><td>Server administrator; restart needed</td></tr>
              <tr><td>Runtime settings (AI routing, discovery times, budgets)</td><td>Backend database (<code>app_settings</code>)</td><td>Administrators in <a href={href('operations')}>Operations → Configuration</a></td></tr>
              <tr><td>AI provider keys</td><td>Backend database, encrypted; never sent to the browser</td><td>Administrators in Operations → AI Providers</td></tr>
              <tr><td>Your AI consent and preferred provider</td><td>Backend database, per user</td><td>You, in <a href={href('account')}>Account → AI and privacy</a></td></tr>
            </tbody>
          </table>
        </div>
        <p className="muted small">No server secret is ever part of the frontend: Vite variables are public and contain only backend names and URLs.</p>
      </section>
    </div>
  )
}

function jump(e: MouseEvent<HTMLAnchorElement>) {
  // Hash routing: scroll instead of changing the route.
  e.preventDefault()
  document.getElementById(e.currentTarget.getAttribute('href')!.slice(1))?.scrollIntoView({ block: 'start' })
}

function AiExecution({ info, isAdmin }: { info: SystemInfo; isAdmin: boolean }) {
  const online = info.workers.filter((w) => w.online)
  // An older backend does not report the switch: treat as enabled.
  const aiOff = info.ai_execution_enabled === false
  const rows: Array<{ name: string; state: 'on' | 'off' | 'waiting'; detail: ReactNode }> = !aiOff
    ? [
        {
          name: 'Local Ollama (on the server)',
          state: info.ai_execution === 'direct' && info.ollama_model ? 'on' : 'off',
          detail: info.ai_execution === 'direct'
            ? (info.ollama_model ? <>Model <code>{info.ollama_model}</code>, called directly by the backend.</> : 'No model configured.')
            : 'Not used: AI calls go to compute nodes.',
        },
        {
          name: 'Compute nodes (workers)',
          state: info.ai_execution !== 'workers' ? 'off' : online.length ? 'on' : 'waiting',
          detail: info.ai_execution !== 'workers'
            ? 'Not used on this backend.'
            : <>{POLICY_LABEL[info.ai_policy] ?? info.ai_policy}. {online.length ? `Online: ${online.map((w) => w.id).join(', ')}.` : 'No node online: AI work waits, rules results are used meanwhile.'}</>,
        },
        {
          name: 'Online providers (Gemini, OpenAI, Anthropic)',
          state: info.online_ai_enabled ? 'on' : 'off',
          detail: info.online_ai_enabled
            ? <>Allowed by the administrator. Used for your data only if you consented in <a href={href('account')}>Account → AI and privacy</a>, within monthly budgets.</>
            : 'Switched off by the administrator (ONLINE_AI_ENABLED).',
        },
      ]
    : []
  return (
    <>
      {aiOff ? (
        <div className="review-card warn">
          <h3>AI is disabled on this server</h3>
          <p>
            <code>AI_EXECUTION_ENABLED=false</code> <Configured />. No Ollama, compute-node or online-provider call is made. Discovery, rules scoring, the fit breakdown,
            career selection, resume validation, cover letters, exports and tracking all keep working; AI-only buttons explain that AI is unavailable.
          </p>
        </div>
      ) : (
        <ul className="sys-ai-list">
          {rows.map((r) => (
            <li key={r.name}>
              <span className={`sys-dot sys-${r.state}`} aria-hidden="true" />
              <div><strong>{r.name}</strong> <span className="muted small">{r.state === 'on' ? 'available' : r.state === 'waiting' ? 'waiting for a node' : 'not in use'}</span><div className="small">{r.detail}</div></div>
            </li>
          ))}
        </ul>
      )}
      <p className="small">AI available right now: <strong>{info.ai_available ? 'yes' : 'no'}</strong></p>
      <div className="review-card">
        <h3>Using your laptop's Ollama with a cloud backend</h3>
        <p className="small">
          A cloud backend cannot reach <code>localhost:11434</code> on your laptop, and Ollama must never be exposed to the internet. The supported way is a
          <strong> compute node</strong>: the worker program on your laptop signs in to the backend with its own credential, connects <em>outbound</em> over HTTPS,
          collects queued AI tasks and returns results. It needs <code>AI_EXECUTION_ENABLED=true</code> and <code>AI_EXECUTION=workers</code> on the server; with the
          Cloud Lightweight profile it is off. <HelpLink article="ai-gateway">AI gateway and providers</HelpLink>
        </p>
      </div>
      <p className="muted small">
        Consent and budgets: online AI is never used for your data unless you allowed that provider; usage stops at your monthly limit.
        {isAdmin && <> Administrators manage providers, routes and budgets in <a href={href('operations')}>Operations</a>. Keys are never shown after saving.</>}
      </p>
    </>
  )
}

function DiagnosticsView() {
  const [d, setD] = useState<Diagnostics | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const load = useCallback(async () => {
    setBusy(true)
    try {
      setD(await getDiagnostics())
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Diagnostics unavailable')
    } finally {
      setBusy(false)
    }
  }, [])
  useEffect(() => { void load() }, [load])

  if (error) return <div className="alert alert-error" role="alert"><p>{error}</p></div>
  if (!d) return <p className="muted">Checking…</p>
  const mem = d.memory
  return (
    <>
      <p className="muted small">
        Checked {relative(d.checked_at)} ({when(d.checked_at)}) · backend v{d.version}.{' '}
        <button className="btn btn-ghost btn-sm" disabled={busy} onClick={() => void load()}>{busy ? 'Checking…' : 'Check again'}</button>
      </p>
      <p className="muted small"><span className="sys-badge sys-measured">measured</span> = read from the running server now. <Configured /> = what the configuration says.</p>
      {d.profile.invalid_value && <div className="alert alert-error"><p>DEPLOYMENT_PROFILE has an unknown value; no profile is applied.</p></div>}
      <div className="sys-grid">
        <section className="review-card">
          <h3>Backend and database</h3>
          <dl className="info-list">
            <div><dt>Database</dt><dd><M m={d.database.connected} show={(v) => (v ? 'connected' : 'not reachable')} /></dd></div>
            <div><dt>Round trip</dt><dd><M m={d.database.round_trip_ms} show={(v) => `${v} ms`} /></dd></div>
            <div><dt>Pool</dt><dd><M m={d.database.pool_open} show={(v) => `${v} open`} />, idle {d.database.pool_idle.value} · max {d.profile.database_max_connections} <Configured /></dd></div>
            <div><dt>Database size</dt><dd><M m={d.database.size_bytes} show={(v) => bytes(v)} /></dd></div>
            <div><dt>Latest migration</dt><dd>{d.database.latest_migration ?? '—'}</dd></div>
            <div><dt>API threads</dt><dd>{d.tokio_worker_threads ?? 'CPU cores (default)'} <Configured /></dd></div>
          </dl>
        </section>
        <section className="review-card">
          <h3>AI</h3>
          <dl className="info-list">
            <div><dt>AI execution</dt><dd>{d.ai.execution_enabled ? 'enabled' : 'disabled'} <Configured /> <span className="muted small">({d.ai.execution_source})</span></dd></div>
            <div><dt>Mode</dt><dd>{d.ai.mode} · AI_ENABLED {String(d.ai.ai_enabled_setting)} · Ollama model {d.ai.ollama_model_configured ? 'set' : 'not set'} <Configured /></dd></div>
            <div><dt>Online providers</dt><dd>{d.ai.online_kill_switch ? (d.ai.online_providers_ready.length ? d.ai.online_providers_ready.join(', ') : 'none ready') : 'switched off'} <Configured /></dd></div>
            <div><dt>Available now</dt><dd><M m={d.ai.available_now} show={(v) => (v ? 'yes' : 'no')} /></dd></div>
            <div><dt>Workers online</dt><dd><M m={d.ai.workers_online} /></dd></div>
            <div><dt>Tasks waiting</dt><dd><M m={d.ai.tasks_pending} /></dd></div>
          </dl>
        </section>
        <section className="review-card">
          <h3>Scheduler and background work</h3>
          <dl className="info-list">
            <div><dt>Discovery</dt><dd>{d.scheduler.discovery_enabled ? `on at ${d.scheduler.discovery_times_ist.join(', ')} IST` : 'off'} <Configured /></dd></div>
            <div><dt>Feed concurrency</dt><dd>{d.profile.discovery_max_concurrent_sources || 'all sources at once'} <Configured /></dd></div>
            <div><dt>Scheduler on this instance</dt><dd><M m={d.scheduler.leader} show={(v) => (v ? 'yes (leader)' : 'no — another instance runs it')} /></dd></div>
            <div><dt>Last discovery</dt><dd>{d.scheduler.last_cycle_status ? `${d.scheduler.last_cycle_status}, started ${relative(d.scheduler.last_cycle_started_at)}` : 'never'}</dd></div>
            <div><dt>Searches running</dt><dd><M m={d.scheduler.searches_running} /></dd></div>
            <div><dt>Analyses waiting</dt><dd><M m={d.scheduler.analyses_waiting} /></dd></div>
          </dl>
        </section>
        <section className="review-card">
          <h3>Storage and memory</h3>
          <dl className="info-list">
            <div><dt>File storage</dt><dd>{d.storage.backend} <Configured />{d.storage.writable && <> · <M m={d.storage.writable} show={(v) => (v ? 'writable' : 'not writable')} /></>}{d.storage.problem && <div className="pipe-error small">{d.storage.problem}</div>}</dd></div>
            <div><dt>Backend process</dt><dd><M m={mem.process_rss_bytes} show={(v) => bytes(v)} /></dd></div>
            <div><dt>Server memory</dt><dd>{mem.host_total_bytes ? <><M m={mem.host_available_bytes} show={(v) => `${bytes(v)} available`} /> of {bytes(mem.host_total_bytes.value)}</> : <M m={null} />}</dd></div>
            <div><dt>Swap</dt><dd>{mem.swap_total_bytes ? (mem.swap_total_bytes.value ? <><M m={mem.swap_free_bytes} show={(v) => `${bytes(v)} free`} /> of {bytes(mem.swap_total_bytes.value)}</> : 'none') : <M m={null} />}</dd></div>
          </dl>
          <p className="muted small">{mem.note}</p>
        </section>
      </div>
    </>
  )
}

const MODE_TEXT: Record<string, string> = {
  rules_only: 'Rules only — Rust processing only; no AI model is ever called.',
  hybrid: 'Hybrid — Rust first; AI only for parts of a job description the rules could not resolve, or when you explicitly ask.',
  ai_enhanced: 'AI enhanced — AI interpretation whenever available and permitted (consent and budgets still apply).',
}

function IntelligenceMode({ info }: { info: SystemInfo }) {
  const mode = info.intelligence_mode ?? 'hybrid'
  const configured = info.configured_intelligence_mode ?? mode
  return (
    <div className="review-card">
      <h3>Intelligence mode <HelpLink article="intelligence-modes" /></h3>
      <p>{MODE_TEXT[mode] ?? mode} <Configured /></p>
      {configured !== mode && <p className="muted small">Configured as {configured}, but AI execution is switched off on this server, so rules-only applies.</p>}
      <p className="muted small">Set by administrators (Operations → Configuration → INTELLIGENCE_MODE). Your browser cannot change it. Every feature keeps a rules-based result when AI is not used.</p>
    </div>
  )
}

const VECTOR_STATE: Record<VectorStatus['state'], string> = {
  semantic: 'Using semantic retrieval',
  deterministic: 'Using deterministic retrieval (this server cannot embed new text)',
  waiting_for_indexing: 'Waiting for indexing',
  missing_model: 'Embedding model missing',
  storage_unavailable: 'Vector storage unavailable',
  embeddings_disabled: 'Embeddings disabled',
}

function VectorSection() {
  const [v, setV] = useState<VectorStatus | null>(null)
  const [error, setError] = useState('')
  useEffect(() => { getVectorStatus().then(setV).catch((e) => setError(e instanceof Error ? e.message : 'Unavailable')) }, [])
  if (error) return <p className="muted small">Vector status unavailable on this backend ({error}).</p>
  if (!v) return <p className="muted">Loading…</p>
  return (
    <div className="review-card">
      <h3>Embeddings and vector search <HelpLink article="semantic-search" /></h3>
      <p><strong>{VECTOR_STATE[v.state]}</strong> — {v.explanation}</p>
      <dl className="info-list">
        <div><dt>Vector storage</dt><dd>{v.storage}{v.pgvector_installed ? ' (pgvector installed)' : ''} <Configured /></dd></div>
        <div><dt>Embedding execution</dt><dd>{v.embedding_execution} <Configured /></dd></div>
        <div><dt>Provider / model</dt><dd>{v.provider ? `${v.provider} · ${v.model} · ${v.dimensions} dimensions` : 'none'} <Configured /></dd></div>
        <div><dt>Your indexed records</dt><dd>{v.indexed} indexed · {v.pending_or_failed} pending or failed ({v.failed} failed)</dd></div>
        <div><dt>Last indexed</dt><dd>{v.last_indexed_at ? when(v.last_indexed_at) : 'never'}</dd></div>
        <div><dt>Semantic search</dt><dd>{v.semantic_search_available ? 'available' : 'not available — word search is used'}</dd></div>
      </dl>
      <p className="muted small">Embeddings help find related records; they never prove a skill, merge jobs or change your selections. They run separately from conversational AI.</p>
    </div>
  )
}

