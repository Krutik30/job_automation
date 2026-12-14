/** AI gateway: online providers, task routes, usage (admin) and per-user
 *  AI privacy (Account). API keys are write-only: nothing here ever
 *  receives one back. */
import { request } from './jobs'

export type ProviderId = 'gemini' | 'openai' | 'anthropic'
export type RouteMode =
  | 'ollama_default' | 'local_only' | 'oracle_only' | 'gemini_only' | 'openai_only' | 'anthropic_only'
  | 'local_preferred' | 'cloud_preferred' | 'any_available'
export type TargetId = 'ollama' | 'ollama_local' | 'ollama_oracle' | ProviderId

export interface AiProvider {
  id: ProviderId
  name: string
  enabled: boolean
  key_configured: boolean
  key_source: 'env' | 'stored' | 'none'
  key_error?: string | null
  default_model?: string | null
  models: string[]
  timeout_secs: number
  max_retries: number
  max_output_tokens: number
  requests_per_minute: number
  max_concurrency: number
  input_usd_per_mtok: number
  output_usd_per_mtok: number
  paid_tier: boolean
  data_policy: string
  data_policy_url: string
  last_test_at?: string | null
  last_test_ok?: boolean | null
  last_error?: string | null
}

export interface AiRoute {
  task: string
  mode: RouteMode
  models: Partial<Record<ProviderId, string>>
  allow_fallback: boolean
  fallback_order: TargetId[]
  user_selectable: boolean
}

export interface ProvidersResponse {
  online_enabled: boolean
  can_store_keys: boolean
  providers: AiProvider[]
  routes: AiRoute[]
  tasks: string[]
  modes: RouteMode[]
  targets: TargetId[]
}

export type ProviderUpdate = Omit<AiProvider, 'id' | 'name' | 'key_configured' | 'key_source' | 'key_error' | 'data_policy' | 'data_policy_url' | 'last_test_at' | 'last_test_ok' | 'last_error'>

export const getProviders = () => request<ProvidersResponse>('/ai/providers')
export const updateProvider = (id: ProviderId, u: ProviderUpdate) =>
  request<ProvidersResponse>(`/ai/providers/${id}`, { method: 'PUT', body: JSON.stringify(u) })
export const setProviderKey = (id: ProviderId, api_key: string) =>
  request<void>(`/ai/providers/${id}/key`, { method: 'PUT', body: JSON.stringify({ api_key }) })
export const deleteProviderKey = (id: ProviderId) => request<void>(`/ai/providers/${id}/key`, { method: 'DELETE' })
export const testProvider = (id: ProviderId) =>
  request<{ ok: boolean; models: string[]; message: string }>(`/ai/providers/${id}/test`, { method: 'POST' })
export const updateRoute = (task: string, r: Omit<AiRoute, 'task'>) =>
  request<ProvidersResponse>(`/ai/routes/${encodeURIComponent(task)}`, { method: 'PUT', body: JSON.stringify(r) })

export interface UsageGroup {
  key: string
  requests: number
  ok: number
  failed: number
  rate_limited: number
  blocked: number
  input_tokens: number
  output_tokens: number
  cost_usd: number
  avg_latency_ms: number
}
export interface UserUsage {
  user_id: string
  email: string
  requests: number
  cost_usd: number
  month_cost_usd: number
  limit_override_usd?: number | null
  consent: boolean
  monthly_limit_usd: number
  remaining_usd: number
}
export interface UsageDashboard {
  days: number
  online_enabled: boolean
  monthly_budget_usd: number
  month_spend_usd: number
  month_remaining_usd: number
  by_provider: UsageGroup[]
  by_model: UsageGroup[]
  by_task: UsageGroup[]
  by_user: UserUsage[]
}
export const getAiUsage = (days = 30) => request<UsageDashboard>(`/ai/usage?days=${days}`)
export const setUserAiLimit = (userId: string, monthly_limit_usd: number | null) =>
  request<void>(`/admin/users/${userId}/ai-limit`, { method: 'PUT', body: JSON.stringify({ monthly_limit_usd }) })

export interface AccountAi {
  online_enabled: boolean
  consent: boolean
  consent_at?: string | null
  allowed_providers: ProviderId[]
  preferred_target?: TargetId | null
  selectable_tasks: string[]
  providers: Array<{ id: ProviderId; name: string; available: boolean; paid_tier: boolean; data_policy: string; data_policy_url: string }>
  month_spend_usd: number
  monthly_limit_usd: number
  remaining_usd: number
  data_sent: string
}
export const getAccountAi = () => request<AccountAi>('/account/ai')
export const updateAccountAi = (u: { consent: boolean; allowed_providers: ProviderId[]; preferred_target: TargetId | null }) =>
  request<AccountAi>('/account/ai', { method: 'PUT', body: JSON.stringify(u) })

export const TASK_LABEL: Record<string, string> = {
  default: 'Other AI tasks',
  job_analysis_bulk: 'Bulk job analysis (discovery)',
  job_analysis: 'Job analysis (on request)',
  resume: 'Resume tailoring',
  resume_import: 'Resume import',
  cover_letter: 'Cover letters',
  interview: 'Interview preparation',
}
export const MODE_LABEL: Record<RouteMode, string> = {
  ollama_default: 'Ollama (current setup)',
  local_only: 'Local Ollama only',
  oracle_only: 'Oracle Ollama only',
  gemini_only: 'Gemini only',
  openai_only: 'OpenAI only',
  anthropic_only: 'Anthropic only',
  local_preferred: 'Local preferred',
  cloud_preferred: 'Cloud preferred',
  any_available: 'Any available',
}
export const TARGET_LABEL: Record<TargetId, string> = {
  ollama: 'Ollama (current setup)',
  ollama_local: 'Local Ollama (your PC)',
  ollama_oracle: 'Oracle Ollama',
  gemini: 'Google Gemini',
  openai: 'OpenAI',
  anthropic: 'Anthropic Claude',
}
