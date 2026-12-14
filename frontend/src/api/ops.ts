import { request } from './jobs'

export type Policy = 'local_only' | 'cloud_only' | 'cloud_preferred' | 'local_preferred' | 'any_available'

export interface Worker {
  id: string
  kind: 'cloud' | 'local'
  enabled: boolean
  online: boolean
  max_concurrent: number
  models: string[]
  ollama_version?: string | null
  worker_version?: string | null
  last_heartbeat_at?: string | null
  status_message?: string | null
  tasks_completed: number
  tasks_failed: number
  running: number
  current_task?: { id: string; purpose: string; model?: string | null; claimed_at?: string | null } | null
  /** env (AI_WORKERS) | provisioned (created in the UI) | revoked */
  credential?: 'env' | 'provisioned' | 'revoked'
  /** Task purposes this compute node accepts (empty = all). */
  task_types?: string[]
  /** Advertised by the node (display only). */
  capabilities?: { label?: string | null; profile?: string | null; platform?: string | null; gpu?: boolean | null; cpus?: number | null; max_concurrent?: number | null }
  completed_24h?: number
  failed_24h?: number
  avg_seconds_24h?: number | null
}

export interface AiTask {
  id: string
  purpose: string
  job_id?: string | null
  status: 'pending' | 'running' | 'completed' | 'failed' | 'cancelled'
  policy: Policy
  model?: string | null
  priority: number
  worker_id?: string | null
  attempts: number
  max_attempts: number
  error?: string | null
  created_at: string
  claimed_at?: string | null
  completed_at?: string | null
}

export interface AiOverview {
  execution: 'direct' | 'workers'
  ai_configured: boolean
  ai_available: boolean
  settings: { paused: boolean; policy: Policy; preferred_worker?: string | null; preferred_model?: string | null; allowed_workers: string[]; timeout_secs: number; max_attempts: number }
  workers: Worker[]
  configured_not_seen: string[]
  counts: { pending: number; running: number; completed_24h: number; failed_24h: number; cancelled_24h: number }
  recent: AiTask[]
  failed: AiTask[]
  analyses_waiting: number
}

export const getAiOverview = () => request<AiOverview>('/ai/overview')
export const updateAiSettings = (u: { paused?: boolean; default_policy?: string; preferred_worker?: string; preferred_model?: string }) =>
  request<AiOverview['settings']>('/ai/settings', { method: 'PUT', body: JSON.stringify(u) })
export const updateWorker = (id: string, u: { enabled?: boolean; max_concurrent?: number }) =>
  request<void>(`/ai/workers/${encodeURIComponent(id)}`, { method: 'PUT', body: JSON.stringify(u) })
export const retryAiTask = (id: string) => request<void>(`/ai/tasks/${id}/retry`, { method: 'POST' })

/** Create (or re-key) a worker credential. The secret is in this response
 *  only — it cannot be read again. */
export const provisionWorker = (id: string, kind: 'cloud' | 'local') =>
  request<{ id: string; kind: string; secret: string; note: string }>('/ai/workers', { method: 'POST', body: JSON.stringify({ id, kind }) })
export const revokeWorker = (id: string) => request<void>(`/ai/workers/${encodeURIComponent(id)}/credentials`, { method: 'DELETE' })
