import { useCallback, useEffect, useState } from 'react'
import { getAiUsage, setUserAiLimit, TASK_LABEL, type UsageDashboard, type UsageGroup } from '../api/aiGateway'

const usd = (n: number) => `$${n.toFixed(n < 1 ? 4 : 2)}`

/** AI usage (admin): requests, tokens, estimated cost, failures, rate
 *  limits and latency per provider, model, task and user, with budgets.
 *  Metadata only: no prompts, responses or keys are stored or shown. */
export default function AiUsagePanel() {
  const [days, setDays] = useState(30)
  const [data, setData] = useState<UsageDashboard | null>(null)
  const [error, setError] = useState('')
  const load = useCallback(async () => {
    try {
      setData(await getAiUsage(days))
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load AI usage')
    }
  }, [days])
  useEffect(() => {
    void load()
  }, [load])

  if (error) return <div className="alert alert-error" role="alert"><p>{error}</p></div>
  if (!data) return <p className="muted">Loading AI usage…</p>
  return (
    <section className="review-card">
      <div className="row" style={{ justifyContent: 'space-between' }}>
        <h3>AI usage</h3>
        <label className="small">
          Period{' '}
          <select value={days} onChange={(e) => setDays(Number(e.target.value))}>
            {[1, 7, 30, 90].map((d) => <option key={d} value={d}>{d === 1 ? 'Last 24 hours' : `Last ${d} days`}</option>)}
          </select>
        </label>
      </div>
      <div className="stat-row">
        <div className="stat"><strong>{data.online_enabled ? 'On' : 'Off'}</strong><span>Online providers (kill switch)</span></div>
        <div className="stat"><strong>{usd(data.month_spend_usd)}</strong><span>Estimated spend this month</span></div>
        <div className="stat"><strong>{usd(data.month_remaining_usd)}</strong><span>Remaining of {usd(data.monthly_budget_usd)} budget</span></div>
      </div>
      <UsageTable title="By provider" rows={data.by_provider} />
      <UsageTable title="By model" rows={data.by_model} />
      <UsageTable title="By task" rows={data.by_task} label={(k) => TASK_LABEL[k] ?? k} />

      <h4>By user</h4>
      <div className="table-wrap">
        <table className="data-table">
          <thead><tr><th>User</th><th>Consent</th><th>Requests</th><th>Cost (period)</th><th>This month</th><th>Monthly limit</th><th>Remaining</th><th /></tr></thead>
          <tbody>
            {data.by_user.map((u) => (
              <tr key={u.user_id}>
                <td>{u.email}</td>
                <td>{u.consent ? 'Yes' : 'No'}</td>
                <td>{u.requests}</td>
                <td>{usd(u.cost_usd)}</td>
                <td>{usd(u.month_cost_usd)}</td>
                <td>{usd(u.monthly_limit_usd)}{u.limit_override_usd != null ? ' (custom)' : ''}</td>
                <td>{usd(u.remaining_usd)}</td>
                <td>
                  <button
                    className="btn btn-ghost btn-sm"
                    onClick={() => {
                      const value = window.prompt(`Monthly online AI limit for ${u.email} in USD (empty = default)`, u.limit_override_usd?.toString() ?? '')
                      if (value === null) return
                      const parsed = value.trim() === '' ? null : Number(value)
                      if (parsed !== null && (Number.isNaN(parsed) || parsed < 0)) return
                      void setUserAiLimit(u.user_id, parsed).then(load, (e: unknown) => setError(e instanceof Error ? e.message : 'Change rejected'))
                    }}
                  >
                    Set limit
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="muted small">Costs are estimates from token counts and the prices entered per provider; the provider's own billing is authoritative.</p>
    </section>
  )
}

function UsageTable({ title, rows, label }: { title: string; rows: UsageGroup[]; label?: (k: string) => string }) {
  return (
    <>
      <h4>{title}</h4>
      {rows.length === 0 ? <p className="muted small">No AI requests in this period.</p> : (
        <div className="table-wrap">
          <table className="data-table">
            <thead><tr><th>{title.replace('By ', '')}</th><th>Requests</th><th>OK</th><th>Failed</th><th>Rate-limited</th><th>Blocked</th><th>Input tokens</th><th>Output tokens</th><th>Est. cost</th><th>Avg time</th></tr></thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.key}>
                  <td>{label ? label(r.key) : r.key}</td>
                  <td>{r.requests}</td>
                  <td>{r.ok}</td>
                  <td>{r.failed}</td>
                  <td>{r.rate_limited}</td>
                  <td>{r.blocked}</td>
                  <td>{r.input_tokens.toLocaleString()}</td>
                  <td>{r.output_tokens.toLocaleString()}</td>
                  <td>{usd(r.cost_usd)}</td>
                  <td>{r.avg_latency_ms ? `${(r.avg_latency_ms / 1000).toFixed(1)} s` : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  )
}
