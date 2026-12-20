import { useEffect, useState } from 'react'
import { getScopes, saveScope, type ScopesView } from '../api/discoveryIntel'
import { Busy, Notice } from './ui/Feedback'
import HelpLink from '../help/HelpLink'

/** Your sources for India and for Global discovery, chosen separately.
 *  "All sources" (no choice saved) = every source that serves the scope. */
export default function ScopeSources() {
  const [view, setView] = useState<ScopesView | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState('')
  useEffect(() => {
    getScopes().then(setView).catch((e) => setError(e instanceof Error ? e.message : 'Could not load sources'))
  }, [])

  async function save(scope: 'india' | 'global', list: string[] | null) {
    setBusy(scope)
    setError('')
    try {
      setView(await saveScope(scope, list))
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not save')
    } finally {
      setBusy('')
    }
  }

  if (!view) return error ? <Notice kind="error">{error}</Notice> : <Busy label="Loading sources" />
  return (
    <section className="scope-sources">
      <h3>Sources for India and Global <HelpLink article="india-global-discovery" /></h3>
      {error && <Notice kind="error">{error}</Notice>}
      <div className="scope-grid">
        {(['india', 'global'] as const).map((scope) => {
          const serving = view.sources.filter((s) => (scope === 'india' ? s.india : s.global))
          const chosen = view.settings.find((x) => x.scope === scope)?.enabled_sources ?? null
          const isOn = (id: string) => (chosen ? chosen.includes(id) : true)
          const toggle = (id: string) => {
            const current = chosen ?? serving.map((s) => s.id)
            const next = current.includes(id) ? current.filter((x) => x !== id) : [...current, id]
            void save(scope, next)
          }
          return (
            <div key={scope} className="review-card">
              <h4>{scope === 'india' ? 'India' : 'Global'}</h4>
              <ul className="scope-list">
                {serving.map((s) => (
                  <li key={s.id}>
                    <label>
                      <input type="checkbox" checked={isOn(s.id)} disabled={busy === scope} onChange={() => toggle(s.id)} /> {s.name}
                      {!s.ready && <span className="muted small"> — not configured on this server</span>}
                    </label>
                    <div className="muted small">{s.access}</div>
                  </li>
                ))}
              </ul>
              {chosen && <button className="btn btn-ghost btn-sm" disabled={busy === scope} onClick={() => void save(scope, null)}>Use all sources</button>}
            </div>
          )
        })}
      </div>
      <p className="muted small">
        Indian job portals such as Naukri, Foundit, TimesJobs, IIMJobs, Hirist, Instahyre and Cutshort are not collected from: they offer no public API for job
        seekers and restrict automated access. Their employers' own career pages and ATS boards are used instead.
      </p>
    </section>
  )
}
