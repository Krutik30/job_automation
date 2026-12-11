import { request } from './jobs'

export interface SystemInfo {
  deployment: string
  environment: string
  version: string
  database: { label: string; name: string; database_id?: string | null; location: 'local' | 'remote'; latest_migration?: number | null }
  ai_execution: 'direct' | 'workers'
  ai_policy: string
  ai_available: boolean
  ollama_model?: string | null
  workers: Array<{ id: string; kind: 'cloud' | 'local'; online: boolean; enabled: boolean; models: string[] }>
}

export const getSystemInfo = () => request<SystemInfo>('/system')

export const POLICY_LABEL: Record<string, string> = {
  local_only: 'Local Ollama only',
  cloud_only: 'Oracle Cloud Ollama only',
  any_available: 'Automatic (any available worker)',
  local_preferred: 'Local preferred, cloud fallback',
  cloud_preferred: 'Cloud preferred, local fallback',
}
