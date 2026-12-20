import type { Job } from '../api/jobs'

export const readable = (s?: string | null) => (s ?? '').replaceAll('_', ' ').replace(/\b\w/g, (c) => c.toUpperCase())

/** "3h ago", "2d ago", or a date for older values. */
export function relative(date?: string | null): string {
  if (!date) return ''
  const ms = Date.now() - new Date(date).getTime()
  if (Number.isNaN(ms)) return ''
  const h = Math.floor(ms / 3_600_000)
  if (h < 1) return 'just now'
  if (h < 24) return `${h}h ago`
  const d = Math.floor(h / 24)
  if (d < 14) return `${d}d ago`
  return new Date(date).toLocaleDateString()
}

export const when = (d?: string | null) => (d ? new Date(d).toLocaleString() : '—')

/** Days since the source posting date (null when the source gave none). */
export function postedDaysAgo(job: Job): number | null {
  if (!job.posted_at) return null
  return Math.floor((Date.now() - new Date(job.posted_at).getTime()) / 86_400_000)
}

/** Ranking tier label; "not enough information" when no meaningful score exists. */
export function matchTier(job: Job): { key: string; label: string } {
  if (job.fit_score == null || job.fit_label === 'insufficient_profile') {
    if (job.analysis_status === 'pending' || job.analysis_status === 'running') return { key: 'pending', label: 'Scoring…' }
    return { key: 'unknown', label: 'Not enough information' }
  }
  switch (job.fit_label) {
    case 'strong_fit':
      return { key: 'strong', label: 'Strong match' }
    case 'good_fit':
      return { key: 'good', label: 'Good match' }
    case 'stretch':
      return { key: 'partial', label: 'Partial match' }
    default:
      return { key: 'low', label: 'Low match' }
  }
}

export function experienceText(job: Job): string | null {
  const { experience_min: min, experience_max: max } = job
  if (min == null && max == null) return null
  if (min != null && max != null) return `${min}–${max} yrs`
  return min != null ? `${min}+ yrs` : `≤ ${max} yrs`
}

/** Salary only when the source published one. */
export function salaryText(job: Job): string | null {
  if (job.salary_text) return job.salary_text
  const fmt = (n: number) => (job.salary_currency === 'INR' && n >= 100000 ? `${(n / 100000).toFixed(n % 100000 ? 1 : 0)} LPA` : n.toLocaleString())
  if (job.salary_min != null && job.salary_max != null) return `${fmt(job.salary_min)} – ${fmt(job.salary_max)}${job.salary_currency && job.salary_currency !== 'INR' ? ` ${job.salary_currency}` : ''}`
  return null
}

/** Indian city aliases, mirrored from backend/src/jobs/locations.rs for client-side filtering. */
export const CITY_ALIASES: Record<string, string[]> = {
  Bengaluru: ['bengaluru', 'bangalore'],
  Chennai: ['chennai', 'madras'],
  Hyderabad: ['hyderabad', 'secunderabad'],
  Pune: ['pune'],
  Mumbai: ['mumbai', 'bombay', 'navi mumbai', 'thane'],
  'Delhi NCR': ['delhi', 'new delhi', 'ncr', 'noida', 'gurugram', 'gurgaon', 'ghaziabad', 'faridabad'],
  Noida: ['noida'],
  Gurugram: ['gurugram', 'gurgaon'],
  Ahmedabad: ['ahmedabad', 'gandhinagar'],
  Kolkata: ['kolkata', 'calcutta'],
}

const word = (text: string, term: string) => new RegExp(`(^|[^a-z])${term.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}([^a-z]|$)`).test(text)

export function locationMatches(filter: string, job: Job): boolean {
  if (!filter) return true
  const loc = (job.location ?? '').toLowerCase()
  if (filter === 'Remote') return job.work_arrangement === 'remote' || loc.includes('remote')
  // A missing location is never treated as India (it may be anywhere).
  if (filter === 'India') return word(loc, 'india') || Object.values(CITY_ALIASES).flat().some((a) => word(loc, a))
  const aliases = CITY_ALIASES[filter]
  return aliases ? aliases.some((a) => word(loc, a)) : loc.includes(filter.toLowerCase())
}

/** Only absolute http(s) links from job data reach `href`, `location` or
 *  `window.open` (audit A-03: never `javascript:` / `data:`). */
export function safeUrl(url?: string | null): string | null {
  if (!url) return null
  const u = url.trim()
  return /^https?:\/\/[^\s]+$/i.test(u) ? u : null
}
