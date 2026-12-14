import { useCallback, useEffect, useState, type ChangeEvent } from 'react'
import {
  deleteProviderKey,
  getProviders,
  MODE_LABEL,
  setProviderKey,
  TARGET_LABEL,
  TASK_LABEL,
  testProvider,
  updateProvider,
  updateRoute,
  type AiProvider,
  type AiRoute,
  type ProviderId,
  type ProvidersResponse,
  type RouteMode,
  type TargetId,
} from '../api/aiGateway'
import { relative } from '../lib/format'

/**
 * Operations → Configuration → AI Providers (admin).
 *
 * - Online providers: enable, models, limits, prices, write-only API keys
 *   and a connectivity test that lists models (nothing is generated or
 *   billed).
 * - Per-task routing: mode, explicit fallback, per-task models, and whether
 *   users may choose their own provider.
 *
 * Keys are never shown. The kill switch and budgets are in the AI settings
 * above (ONLINE_AI_ENABLED, AI_MONTHLY_BUDGET_USD, AI_USER_MONTHLY_BUDGET_USD).
 */
export default function AiProvidersPanel() {
  const [data, setData] = useState<ProvidersResponse | null>(null)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const load = useCallback(async () => {
    try {
      setData(await getProviders())
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load AI providers')
    }
  }, [])
  useEffect(() => {
    void load()
  }, [load])

  async function act(fn: () => Promise<unknown>, done?: string) {
    setError('')
    setNotice('')
    try {
      const result = await fn()
      if (result && typeof result === 'object' && 'providers' in result) setData(result as ProvidersResponse)
      else await load()
      if (done) setNotice(done)
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Change rejected')
    }
  }

  if (!data) return error ? <div className="alert alert-error" role="alert"><p>{error}</p></div> : <p className="muted">Loading AI providers…</p>
  return (
    <section className="review-card">
      <h3>AI Providers</h3>
      <p className="muted small">
        Ollama keeps working as before. Online providers are used only when a task route below selects them, the kill switch
        (<code>ONLINE_AI_ENABLED</code>) is on, the user has allowed that provider in Account, and budgets remain.
      </p>
      {!data.online_enabled && <div className="alert" role="status"><p>Online providers are switched off (kill switch). No data is sent to Gemini, OpenAI or Anthropic.</p></div>}
      {!data.can_store_keys && (
        <div className="alert" role="status"><p>Keys cannot be stored here until <code>AI_CREDENTIALS_KEY</code> is set on the backend. Environment keys (<code>GEMINI_API_KEY</code>, …) still work.</p></div>
      )}
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
      {notice && <div className="alert alert-success" role="status"><p>{notice}</p></div>}

      <div className="worker-grid">
        {data.providers.map((p) => <ProviderCard key={p.id} p={p} canStore={data.can_store_keys} act={act} />)}
      </div>

      <h4>Task routing</h4>
      <p className="muted small">
        Strict modes (“… only”, “Ollama (current setup)”, a user's own choice) never switch provider. Preferred modes use further targets only when fallback is allowed;
        “Any available” always tries the order. Default order: local Ollama, Oracle Ollama, Gemini, OpenAI, Anthropic.
      </p>
      <ul className="config-list">
        {data.routes.map((r) => <RouteRow key={r.task} r={r} modes={data.modes} targets={data.targets} act={act} />)}
      </ul>
    </section>
  )
}

type Act = (fn: () => Promise<unknown>, done?: string) => Promise<void>

function ProviderCard({ p, canStore, act }: { p: AiProvider; canStore: boolean; act: Act }) {
  const [f, setF] = useState(p)
  const [models, setModels] = useState(p.models.join(', '))
  const [key, setKey] = useState('')
  const [test, setTest] = useState<{ ok: boolean; message: string; models: string[] } | null>(null)
  useEffect(() => {
    setF(p)
    setModels(p.models.join(', '))
  }, [p])
  const num = (k: keyof AiProvider) => (e: ChangeEvent<HTMLInputElement>) => setF({ ...f, [k]: Number(e.target.value) })

  function save() {
    void act(
      () =>
        updateProvider(p.id, {
          enabled: f.enabled,
          default_model: f.default_model?.trim() || null,
          models: models.split(',').map((m) => m.trim()).filter(Boolean),
          timeout_secs: f.timeout_secs,
          max_retries: f.max_retries,
          max_output_tokens: f.max_output_tokens,
          requests_per_minute: f.requests_per_minute,
          max_concurrency: f.max_concurrency,
          input_usd_per_mtok: f.input_usd_per_mtok,
          output_usd_per_mtok: f.output_usd_per_mtok,
          paid_tier: f.paid_tier,
        }),
      `${p.name} saved.`,
    )
  }

  return (
    <article className={`worker-card ${p.enabled && p.key_configured ? 'is-online' : ''}`}>
      <header>
        <strong>{p.name}</strong>
        <span className="tag">{p.enabled ? (p.key_configured ? 'Enabled' : 'No key') : 'Disabled'}</span>
      </header>
      <p className="small muted">{p.data_policy} <a href={p.data_policy_url} target="_blank" rel="noreferrer">Terms ↗</a></p>
      <p className="small">
        Key: {p.key_configured ? (p.key_source === 'env' ? 'from the backend environment' : 'stored encrypted') : 'not set'}
        {p.key_error ? <span className="pipe-error"> · {p.key_error}</span> : null}
        {p.last_test_at ? <> · tested {relative(p.last_test_at)} {p.last_test_ok ? '✓' : `✗ ${p.last_error ?? ''}`}</> : null}
      </p>
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault()
          const value = key
          setKey('')
          void act(() => setProviderKey(p.id, value), 'Key saved (encrypted). It will not be shown again.')
        }}
      >
        <input type="password" autoComplete="off" placeholder={p.key_configured ? 'Replace key' : 'API key'} value={key} onChange={(e) => setKey(e.target.value)} disabled={!canStore} aria-label={`${p.name} API key`} />
        <button className="btn btn-secondary btn-sm" disabled={!canStore || key.trim().length < 20}>Save key</button>
        {p.key_source === 'stored' && (
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => window.confirm(`Remove the stored ${p.name} key?`) && void act(() => deleteProviderKey(p.id), 'Key removed.')}>Remove key</button>
        )}
        <button
          type="button"
          className="btn btn-ghost btn-sm"
          disabled={!p.key_configured}
          title="Lists models with the key; nothing is generated or billed"
          onClick={() => void act(async () => setTest(await testProvider(p.id)))}
        >
          Test connection
        </button>
      </form>
      {test && <p className={`small ${test.ok ? 'ok-text' : 'pipe-error'}`}>{test.message}</p>}

      <div className="form-grid">
        <label className="field"><span>Enabled</span>
          <select value={String(f.enabled)} onChange={(e) => setF({ ...f, enabled: e.target.value === 'true' })}><option value="false">No</option><option value="true">Yes</option></select>
        </label>
        <label className="field"><span>Default model</span>
          <input list={`models-${p.id}`} value={f.default_model ?? ''} onChange={(e) => setF({ ...f, default_model: e.target.value })} placeholder="model id" />
          <datalist id={`models-${p.id}`}>{(test?.models ?? f.models).map((m) => <option key={m} value={m} />)}</datalist>
        </label>
        <label className="field"><span>Allowed models (comma-separated)</span><input value={models} onChange={(e) => setModels(e.target.value)} /></label>
        <label className="field"><span>Timeout (s)</span><input type="number" min={10} max={600} value={f.timeout_secs} onChange={num('timeout_secs')} /></label>
        <label className="field"><span>Retries</span><input type="number" min={0} max={5} value={f.max_retries} onChange={num('max_retries')} /></label>
        <label className="field"><span>Max output tokens</span><input type="number" min={256} max={64000} value={f.max_output_tokens} onChange={num('max_output_tokens')} /></label>
        <label className="field"><span>Requests / minute</span><input type="number" min={1} max={10000} value={f.requests_per_minute} onChange={num('requests_per_minute')} /></label>
        <label className="field"><span>Concurrent requests</span><input type="number" min={1} max={32} value={f.max_concurrency} onChange={num('max_concurrency')} /></label>
        <label className="field"><span>Input price (USD / 1M tokens)</span><input type="number" min={0} step="0.01" value={f.input_usd_per_mtok} onChange={num('input_usd_per_mtok')} /></label>
        <label className="field"><span>Output price (USD / 1M tokens)</span><input type="number" min={0} step="0.01" value={f.output_usd_per_mtok} onChange={num('output_usd_per_mtok')} /></label>
        <label className="field"><span>Billing</span>
          <select value={String(f.paid_tier)} onChange={(e) => setF({ ...f, paid_tier: e.target.value === 'true' })}>
            <option value="false">Free / unpaid tier</option>
            <option value="true">Paid (billing active)</option>
          </select>
        </label>
      </div>
      <p className="muted small">Prices are only for cost estimates; copy them from the provider's pricing page. Free and paid tiers have different data-use terms.</p>
      <button className="btn btn-primary btn-sm" onClick={save}>Save {p.name}</button>
    </article>
  )
}

function RouteRow({ r, modes, targets, act }: { r: AiRoute; modes: RouteMode[]; targets: TargetId[]; act: Act }) {
  const [f, setF] = useState(r)
  useEffect(() => setF(r), [r])
  const changed = JSON.stringify(f) !== JSON.stringify(r)
  return (
    <li className="config-row">
      <div>
        <strong>{TASK_LABEL[r.task] ?? r.task}</strong>
        <div className="row small">
          <select aria-label="Mode" value={f.mode} onChange={(e) => setF({ ...f, mode: e.target.value as RouteMode })}>
            {modes.map((m) => <option key={m} value={m}>{MODE_LABEL[m]}</option>)}
          </select>
          <label><input type="checkbox" checked={f.allow_fallback} onChange={(e) => setF({ ...f, allow_fallback: e.target.checked })} /> Allow fallback</label>
          <label><input type="checkbox" checked={f.user_selectable} onChange={(e) => setF({ ...f, user_selectable: e.target.checked })} /> Users choose</label>
        </div>
        <div className="row small">
          <label>
            Order{' '}
            <input
              value={f.fallback_order.join(', ')}
              placeholder={targets.filter((t) => t !== 'ollama').join(', ')}
              onChange={(e) => setF({ ...f, fallback_order: e.target.value.split(',').map((t) => t.trim()).filter(Boolean) as TargetId[] })}
              title={targets.map((t) => `${t} = ${TARGET_LABEL[t]}`).join('\n')}
            />
          </label>
          {(['gemini', 'openai', 'anthropic'] as ProviderId[]).map((pid) => (
            <label key={pid}>
              {pid} model{' '}
              <input
                value={f.models[pid] ?? ''}
                placeholder="provider default"
                onChange={(e) => {
                  const models = { ...f.models }
                  if (e.target.value.trim()) models[pid] = e.target.value.trim()
                  else delete models[pid]
                  setF({ ...f, models })
                }}
              />
            </label>
          ))}
        </div>
      </div>
      <button
        className="btn btn-secondary btn-sm"
        disabled={!changed}
        onClick={() => {
          const { task, ...rest } = f
          void act(() => updateRoute(task, rest), `${TASK_LABEL[task] ?? task} routing saved.`)
        }}
      >
        Save
      </button>
    </li>
  )
}
