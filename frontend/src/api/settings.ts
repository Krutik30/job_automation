/** Operations → Configuration (admin). Values of secret settings are never
 *  returned — only "configured" or null. */
import { request } from './jobs'
import type { AiOverview } from './ops'
import type { SystemInfo } from './system'

export type SettingKind =
  | { type: 'bool' }
  | { type: 'int'; min: number; max: number }
  | { type: 'choice'; options: string[] }
  | { type: 'times' }
  | { type: 'text'; max: number }

export interface Setting {
  key: string
  group: 'ai' | 'discovery' | 'applications' | 'security' | 'infrastructure' | 'sources'
  label: string
  description: string
  kind: SettingKind
  editable: boolean
  restart_required: boolean
  secret: boolean
  default?: string | null
  value?: string | null
  /** ui | environment | default | unset */
  source: 'ui' | 'environment' | 'default' | 'unset'
}

export interface ProviderStatus {
  id: string
  name: string
  status: 'live' | 'configured' | 'failing' | 'credentials_required' | 'disabled'
  last_success_at?: string | null
  last_error?: string | null
  required_env: string[]
}

export interface ConfigResponse {
  settings: Setting[]
  ai: AiOverview['settings']
  workers: AiOverview
  providers: ProviderStatus[]
  system: SystemInfo
}

export const getConfig = () => request<ConfigResponse>('/config')
/** `value: null` removes the UI override (environment/default applies). */
export const setSetting = (key: string, value: string | null) =>
  request<Setting[]>(`/config/${encodeURIComponent(key)}`, { method: 'PUT', body: JSON.stringify({ value }) })
