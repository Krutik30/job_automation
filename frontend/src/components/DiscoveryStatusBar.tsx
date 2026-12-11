import { useEffect, useState } from 'react'
import { getDiscoveryStatus, retryDiscovery, runDiscovery, type DiscoveryStatus } from '../api/discovery'
import { relative, when } from '../lib/format'

/** Concise automated-discovery status (no source management): running /
 *  last success / next run / new + updated jobs / failed sources, plus any
 *  missing provider credentials (variable names only). */
export default function DiscoveryStatusBar({ onFinished, compact }: { onFinished?: () => void; compact?: boolean }) {
  const [status, setStatus] = useState<DiscoveryStatus | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [showSetup, setShowSetup] = useState(false)
  const running = Boolean(status?.running)

  useEffect(() => {
    let alive = true
    let timer: ReturnType<typeof setTimeout> | undefined
    let wasRunning = false
    const load = async () => {
      try {
        const s = await getDiscoveryStatus()
        if (!alive) return
        setStatus(s)
        setError('')
        if (wasRunning && !s.running) onFinished?.()
        wasRunning = Boolean(s.running)
      } catch (e) {
        if (alive) setError(e instanceof Error ? e.message : 'Discovery status unavailable')
      }
      // Poll quickly while running, slowly otherwise.
      if (alive) timer = setTimeout(load, wasRunning ? 5000 : 60000)
    }
    void load()
    return () => {
      alive = false
      if (timer) clearTimeout(timer)
    }
  }, [onFinished])

  async function start(retry: boolean) {
    setBusy(true)
    setError('')
    try {
      await (retry ? retryDiscovery() : runDiscovery())
      setStatus(await getDiscoveryStatus())
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not start discovery')
    } finally {
      setBusy(false)
    }
  }

  if (!status) return error ? <div className="discovery-bar is-error" role="status">{error}</div> : null
  const last = status.last
  const missing = status.providers.filter((p) => p.status === 'credentials_required')
  const failing = last?.failed_sources.length ?? 0

  return (
    <div className={`discovery-bar ${compact ? 'is-compact' : ''}`} role="status" aria-live="polite">
      <span className={`dot ${running ? 'dot-running' : failing ? 'dot-warn' : 'dot-ok'}`} aria-hidden="true" />
      <div className="discovery-text">
        {running ? (
          <strong>Discovering jobs… {status.running!.profiles_completed}/{status.running!.profiles_total} profiles</strong>
        ) : (
          <strong>{status.last_success_at ? `Last discovery ${relative(status.last_success_at)}` : 'No discovery has run yet'}</strong>
        )}
        <span>
          {last && !running && <>{last.new_jobs} new · {last.updated_jobs} updated{failing > 0 ? ` · ${failing} source${failing > 1 ? 's' : ''} failed` : ''} · </>}
          {status.enabled
            ? status.next_scheduled_at
              ? `Next ${when(status.next_scheduled_at)} (${status.schedule.join(' & ')} IST)`
              : ''
            : 'Automatic discovery is turned off (DISCOVERY_ENABLED)'}
        </span>
      </div>
      <div className="discovery-actions">
        {failing > 0 && !running && (
          <button className="btn btn-ghost" disabled={busy} onClick={() => void start(true)} title={last?.failed_sources.join(', ')}>
            Retry failed
          </button>
        )}
        <button className="btn btn-secondary" disabled={busy || running} onClick={() => void start(false)}>
          {running ? 'Running…' : 'Discover now'}
        </button>
        {missing.length > 0 && (
          <button className="btn btn-ghost" aria-expanded={showSetup} onClick={() => setShowSetup((v) => !v)}>
            {missing.length} source{missing.length > 1 ? 's' : ''} need setup
          </button>
        )}
      </div>
      {showSetup && missing.length > 0 && (
        <div className="discovery-setup">
          <p>These India job APIs need free credentials. Add them to <code>backend/.env</code> and restart the backend:</p>
          <ul>
            {missing.map((p) => (
              <li key={p.id}>
                <strong>{p.name}</strong>: {p.required_env.map((v) => <code key={v}>{v}</code>)}
              </li>
            ))}
          </ul>
          <p className="muted">Keys stay on the backend; they are never sent to this page.</p>
        </div>
      )}
      {error && <span className="discovery-error">{error}</span>}
    </div>
  )
}
