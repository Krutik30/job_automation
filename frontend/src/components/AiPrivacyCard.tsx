import { useCallback, useEffect, useState } from 'react'
import { getAccountAi, TARGET_LABEL, TASK_LABEL, updateAccountAi, type AccountAi, type ProviderId, type TargetId } from '../api/aiGateway'
import HelpLink from '../help/HelpLink'

const usd = (n: number) => `$${n.toFixed(2)}`

/** Account → AI and privacy. External AI is off until you allow it, per
 *  provider. When off, AI runs only on this backend's Ollama. */
export default function AiPrivacyCard() {
  const [data, setData] = useState<AccountAi | null>(null)
  const [error, setError] = useState('')
  const [saved, setSaved] = useState('')
  const load = useCallback(async () => {
    try {
      setData(await getAccountAi())
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load AI settings')
    }
  }, [])
  useEffect(() => {
    void load()
  }, [load])

  async function save(next: { consent: boolean; allowed_providers: ProviderId[]; preferred_target: TargetId | null }) {
    setError('')
    setSaved('')
    try {
      setData(await updateAccountAi(next))
      setSaved('Saved. It applies to the next AI task.')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not save')
    }
  }

  if (!data) return error ? <div className="alert alert-error" role="alert"><p>{error}</p></div> : null
  const current = { consent: data.consent, allowed_providers: data.allowed_providers, preferred_target: data.preferred_target ?? null }
  const available = data.providers.filter((p) => p.available)
  return (
    <section className="review-card">
      <h3>AI and privacy <HelpLink article="privacy-security" /></h3>
      <p className="small">
        By default your data is processed only by this backend's own AI (Ollama). <strong>Online AI providers receive your data only if you allow it here.</strong>
      </p>
      <p className="muted small">What is sent: {data.data_sent}</p>
      {!data.online_enabled && <p className="muted small">Online providers are currently switched off by the administrator.</p>}
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
      {saved && <div className="alert alert-success" role="status"><p>{saved}</p></div>}

      <label className="row">
        <input
          type="checkbox"
          checked={data.consent}
          onChange={(e) => void save({ ...current, consent: e.target.checked, allowed_providers: e.target.checked ? current.allowed_providers : [] })}
        />
        Allow my career data to be sent to the online AI providers I select below
      </label>
      {data.consent_at && <p className="muted small">Allowed since {new Date(data.consent_at).toLocaleString()}.</p>}

      <ul className="config-list">
        {data.providers.map((p) => (
          <li key={p.id} className="config-row">
            <div>
              <label className="row">
                <input
                  type="checkbox"
                  disabled={!data.consent || !p.available}
                  checked={data.allowed_providers.includes(p.id)}
                  onChange={(e) => {
                    const allowed = e.target.checked ? [...current.allowed_providers, p.id] : current.allowed_providers.filter((x) => x !== p.id)
                    void save({ ...current, allowed_providers: allowed })
                  }}
                />
                <strong>{p.name}</strong>
                <span className="tag">{!p.available ? 'Not configured' : p.paid_tier ? 'Paid tier' : 'Free tier'}</span>
              </label>
              <div className="muted small">{p.data_policy} <a href={p.data_policy_url} target="_blank" rel="noreferrer">Terms ↗</a></div>
            </div>
          </li>
        ))}
      </ul>

      {data.selectable_tasks.length > 0 && (
        <label className="field">
          <span>My provider for {data.selectable_tasks.map((t) => TASK_LABEL[t] ?? t).join(', ')}</span>
          <select value={data.preferred_target ?? ''} onChange={(e) => void save({ ...current, preferred_target: (e.target.value || null) as TargetId | null })}>
            <option value="">Administrator's default</option>
            <option value="ollama">{TARGET_LABEL.ollama}</option>
            {available.map((p) => <option key={p.id} value={p.id} disabled={!data.allowed_providers.includes(p.id)}>{p.name}{data.allowed_providers.includes(p.id) ? '' : ' (allow it first)'}</option>)}
          </select>
        </label>
      )}
      <p className="small">This month: {usd(data.month_spend_usd)} of {usd(data.monthly_limit_usd)} ({usd(data.remaining_usd)} left). Online AI stops for you when the limit is reached.</p>
    </section>
  )
}
