import { useCallback, useEffect, useMemo, useState } from 'react'
import { searchJobs, type JobSort, type PostedWithin } from '../api/discovery'
import { listSearchProfiles, patchJob, REGION_LABEL, sourceName, type DiscoveryScope, type Job, type Region, type SearchProfile } from '../api/jobs'
import DuplicateReview from '../components/DuplicateReview'
import ScopeSources from '../components/ScopeSources'
import SemanticSearch from '../components/SemanticSearch'
import DiscoveryDashboard from '../components/DiscoveryDashboard'
import DiscoveryStatusBar from '../components/DiscoveryStatusBar'
import JobCard from '../components/JobCard'
import JobDetail from '../components/JobDetail'
import SearchProfiles from '../components/SearchProfiles'
import { CITY_ALIASES, locationMatches } from '../lib/format'
import { useMediaQuery } from '../lib/router'
import HelpLink from '../help/HelpLink'

const PAGE = 200
const FRESHNESS: Array<[PostedWithin | 0, string]> = [[0, 'Any time'], [1, 'Last 24 hours'], [3, 'Last 3 days'], [7, 'Last 7 days'], [14, 'Last 14 days'], [30, 'Last 30 days']]
const SORTS: Array<[JobSort, string]> = [['match', 'Best match'], ['posted', 'Newest posted'], ['discovered', 'Recently discovered'], ['company', 'Company A–Z']]
const FIT_LEVELS: Array<[number, string]> = [[0, 'Any match'], [35, 'Partial or better'], [55, 'Good or better'], [75, 'Strong only']]

interface Filters {
  q: string
  location: string
  mode: string
  years: string
  skill: string
  salaryLpa: string
  employment: string
  company: string
  source: string
  minFit: number
  hideRejected: boolean
  region: string
}
const EMPTY: Filters = { q: '', location: '', mode: '', years: '', skill: '', salaryLpa: '', employment: '', company: '', source: '', minFit: 0, hideRejected: true, region: '' }
const SCOPE_KEY = 'jsos_discover_scope'
const SCOPES: Array<[DiscoveryScope, string]> = [['india', 'India'], ['global', 'Global'], ['all', 'All jobs']]
const savedScope = (): DiscoveryScope => {
  try {
    const v = localStorage.getItem(SCOPE_KEY)
    return v === 'global' || v === 'all' || v === 'india' ? v : 'india'
  } catch {
    return 'india'
  }
}

/** Client-side refinement over the loaded (server-ranked) jobs. Missing
 *  data never excludes a job unless that filter is explicitly set. */
function applyFilters(jobs: Job[], f: Filters): Job[] {
  const q = f.q.trim().toLowerCase()
  const skill = f.skill.trim().toLowerCase()
  const years = f.years ? Number(f.years) : null
  const salaryMin = f.salaryLpa ? Number(f.salaryLpa) * 100000 : null
  return jobs.filter((j) => {
    if (f.hideRejected && j.status === 'rejected') return false
    if (q && !`${j.title} ${j.company} ${j.location ?? ''} ${j.description_preview ?? ''}`.toLowerCase().includes(q)) return false
    if (!locationMatches(f.location, j)) return false
    if (f.mode && j.work_arrangement !== f.mode) return false
    // Experience: hide only jobs that state a minimum above your years.
    if (years != null && j.experience_min != null && j.experience_min > years) return false
    if (skill && ![...(j.required_skills ?? []), ...(j.matching_skills ?? [])].some((s) => s.toLowerCase().includes(skill)) && !(j.description_preview ?? '').toLowerCase().includes(skill)) return false
    if (salaryMin != null && !((j.salary_max ?? j.salary_min ?? 0) >= salaryMin && j.salary_currency === 'INR')) return false
    if (f.employment && !(j.employment_type ?? '').toLowerCase().includes(f.employment)) return false
    if (f.company && !j.company.toLowerCase().includes(f.company.trim().toLowerCase())) return false
    if (f.source && j.source !== f.source) return false
    if (f.minFit > 0 && (j.fit_score == null || j.fit_score < f.minFit)) return false
    if (f.region && (j.region ?? 'unknown') !== f.region) return false
    return true
  })
}

export default function Discover({ onOpenResumeStudio }: { onOpenResumeStudio: (job: Job) => void }) {
  const wide = useMediaQuery('(min-width: 1280px)')
  const [jobs, setJobs] = useState<Job[]>([])
  const [loading, setLoading] = useState(true)
  const [more, setMore] = useState(false)
  const [error, setError] = useState('')
  const [sort, setSort] = useState<JobSort>('match')
  const [posted, setPosted] = useState<PostedWithin | 0>(0)
  const [profileId, setProfileId] = useState('')
  const [profiles, setProfiles] = useState<SearchProfile[]>([])
  const [filters, setFilters] = useState<Filters>(EMPTY)
  const [selected, setSelected] = useState<Job | null>(null)
  const [filtersOpen, setFiltersOpen] = useState(false)
  const [manageProfiles, setManageProfiles] = useState(false)
  const [reviewDuplicates, setReviewDuplicates] = useState(false)
  // India is the default focus; the choice is remembered in this browser.
  const [scope, setScopeState] = useState<DiscoveryScope>(savedScope)
  const setScope = (s: DiscoveryScope) => {
    setScopeState(s)
    try { localStorage.setItem(SCOPE_KEY, s) } catch { /* storage unavailable */ }
  }

  const load = useCallback(
    async (offset = 0) => {
      if (offset === 0) setLoading(true)
      try {
        const page = await searchJobs({ sort, postedWithinDays: posted || undefined, searchProfileId: profileId || undefined, limit: PAGE, offset, scope })
        setJobs((prev) => (offset === 0 ? page : [...prev, ...page.filter((p) => !prev.some((x) => x.id === p.id))]))
        setMore(page.length === PAGE)
        setError('')
      } catch (e) {
        setError(e instanceof Error ? e.message : 'Could not load jobs')
      } finally {
        setLoading(false)
      }
    },
    [sort, posted, profileId, scope],
  )
  useEffect(() => {
    void load(0)
  }, [load])
  const refresh = useCallback(() => void load(0), [load])

  // Search profiles for the left panel; reloaded when the manager closes.
  useEffect(() => {
    if (manageProfiles) return
    let alive = true
    listSearchProfiles()
      .then((list) => alive && setProfiles(list))
      .catch(() => {
        /* the panel still offers "All discovered jobs" */
      })
    return () => {
      alive = false
    }
  }, [manageProfiles])

  const shown = useMemo(() => applyFilters(jobs, filters), [jobs, filters])
  const duplicatesToReview = useMemo(() => jobs.filter((j) => (j.possible_duplicates ?? 0) > 0).length, [jobs])
  const sources = useMemo(() => [...new Set(jobs.map((j) => j.source ?? 'manual'))].sort(), [jobs])
  const activeFilters = Object.entries(filters).filter(([k, v]) => (k === 'hideRejected' ? !v : Boolean(v))).length + (posted ? 1 : 0)

  const update = (job: Job) => {
    setJobs((list) => list.map((j) => (j.id === job.id ? { ...j, ...job } : j)))
    setSelected((s) => (s?.id === job.id ? { ...s, ...job } : s))
  }
  async function toggleSave(job: Job) {
    const next = job.status === 'shortlisted' ? 'reviewed' : 'shortlisted'
    try {
      update({ ...(await patchJob(job.id, { status: next })), status: next })
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not update the job')
    }
  }
  const set = <K extends keyof Filters>(key: K, value: Filters[K]) => setFilters((f) => ({ ...f, [key]: value }))

  const detail = selected && (
    <JobDetail
              job={selected}
              variant={wide ? 'panel' : 'overlay'}
              onClose={() => setSelected(null)}
              onJobChanged={update}
              onDeleted={(id) => {
                setJobs((list) => list.filter((j) => j.id !== id))
                setSelected(null)
              }}
              onOpenResumeStudio={onOpenResumeStudio}
              onAnalyzed={refresh}
            />
  )

  const filterPanel = (
    <div className="filters">
      <section className="filter-group">
        <div className="filter-head">
          <h3>Search profiles <HelpLink article="job-discovery" /></h3>
          <button className="btn btn-link" onClick={() => setManageProfiles(true)}>Manage</button>
        </div>
        <ul className="profile-list">
          <li><button className={!profileId ? 'active' : ''} onClick={() => setProfileId('')}>All discovered jobs</button></li>
          {profiles.map((p) => (
            <li key={p.id}>
              <button className={profileId === p.id ? 'active' : ''} onClick={() => setProfileId(p.id)}>
                {p.name}
                {!p.enabled && <small> · paused</small>}
              </button>
            </li>
          ))}
        </ul>
      </section>
      <section className="filter-group">
        <h3>Filters</h3>
        <label>Posted<select value={posted} onChange={(e) => setPosted(Number(e.target.value) as PostedWithin | 0)}>{FRESHNESS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></label>
        <label>Location<select value={filters.location} onChange={(e) => set('location', e.target.value)}>
          <option value="">Any location</option><option value="India">India</option><option value="Remote">Remote</option>
          {Object.keys(CITY_ALIASES).map((c) => <option key={c} value={c}>{c}</option>)}
        </select></label>
        <label>Region<select value={filters.region} onChange={(e) => set('region', e.target.value)}>
          <option value="">Any region in this scope</option>
          {(Object.keys(REGION_LABEL) as Region[]).map((r) => <option key={r} value={r}>{REGION_LABEL[r]}</option>)}
        </select></label>
        <label>Work mode<select value={filters.mode} onChange={(e) => set('mode', e.target.value)}>
          <option value="">Any</option><option value="remote">Remote</option><option value="hybrid">Hybrid</option><option value="onsite">On-site</option>
        </select></label>
        <label>Match<select value={filters.minFit} onChange={(e) => set('minFit', Number(e.target.value))}>{FIT_LEVELS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></label>
        <label>My experience (years)<input type="number" min={0} max={50} inputMode="numeric" value={filters.years} onChange={(e) => set('years', e.target.value)} placeholder="e.g. 5" /></label>
        <label>Skill<input value={filters.skill} onChange={(e) => set('skill', e.target.value)} placeholder="e.g. Rust" /></label>
        <label>Min salary (LPA, INR)<input type="number" min={0} inputMode="decimal" value={filters.salaryLpa} onChange={(e) => set('salaryLpa', e.target.value)} placeholder="Only jobs that state a salary" /></label>
        <label>Employment<select value={filters.employment} onChange={(e) => set('employment', e.target.value)}>
          <option value="">Any</option><option value="full">Full-time</option><option value="part">Part-time</option><option value="contract">Contract</option><option value="intern">Internship</option>
        </select></label>
        <label>Company<input value={filters.company} onChange={(e) => set('company', e.target.value)} placeholder="Company name" /></label>
        <label>Source<select value={filters.source} onChange={(e) => set('source', e.target.value)}>
          <option value="">All sources</option>{sources.map((s) => <option key={s} value={s}>{sourceName(s)}</option>)}
        </select></label>
        <label className="check"><input type="checkbox" checked={filters.hideRejected} onChange={(e) => set('hideRejected', e.target.checked)} /> Hide rejected</label>
        {activeFilters > 0 && <button className="btn btn-ghost" onClick={() => { setFilters(EMPTY); setPosted(0) }}>Clear filters</button>}
      </section>
    </div>
  )

  return (
    <div className={`discover ${selected && wide ? 'has-detail' : ''}`}>
      <aside className={`discover-filters ${filtersOpen ? 'is-open' : ''}`} aria-label="Search profiles and filters">
        <div className="drawer-head"><h2>Filters</h2><button className="icon-btn" aria-label="Close filters" onClick={() => setFiltersOpen(false)}>×</button></div>
        {filterPanel}
        <button className="btn btn-primary drawer-apply" onClick={() => setFiltersOpen(false)}>Show {shown.length} jobs</button>
      </aside>
      {filtersOpen && <div className="scrim" onClick={() => setFiltersOpen(false)} />}

      <section className="discover-results" aria-label="Jobs">
        <header className="page-head">
          <div>
            <h1>Discover</h1>
            <p className="muted">
              {loading ? 'Loading jobs…' : `${shown.length} of ${jobs.length}${more ? '+' : ''} jobs · all discovered jobs, best matches first`}
            </p>
          </div>
          <div className="results-tools">
            <button className="btn btn-secondary filters-toggle" onClick={() => setFiltersOpen(true)}>Filters{activeFilters ? ` (${activeFilters})` : ''}</button>
            <label className="sort">
              <span className="visually-hidden">Sort</span>
              <select value={sort} onChange={(e) => setSort(e.target.value as JobSort)}>{SORTS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select>
            </label>
          </div>
        </header>
        <div className="scope-tabs" role="group" aria-label="Discovery scope">
          {SCOPES.map(([s, label]) => (
            <button key={s} type="button" aria-pressed={scope === s} onClick={() => setScope(s)}>{label}</button>
          ))}
        </div>
        <span className="muted small"> {scope === 'india' ? 'Jobs in India, hybrid in India and remote within India.' : scope === 'global' ? 'Global remote and other countries.' : 'Everything, including jobs whose location is unknown.'} <HelpLink article="india-global-discovery" /></span>
        {duplicatesToReview > 0 && (
          <button className="btn btn-ghost btn-sm" onClick={() => setReviewDuplicates(true)}>Possible duplicates to review ({duplicatesToReview})</button>
        )}
        <DiscoveryStatusBar onFinished={refresh} compact />
        <details className="coverage-details">
          <summary>Discovery coverage — methods, sources, queries and quotas</summary>
          <DiscoveryDashboard />
        </details>
        <SemanticSearch types={['job']} scope={scope} placeholder="Search by meaning, e.g. remote roles involving healthcare technology" />
        <div className="search-box">
          <input type="search" value={filters.q} onChange={(e) => set('q', e.target.value)} placeholder="Search title, company, location…" aria-label="Search jobs" />
        </div>
        {error && <div className="alert alert-error" role="alert"><p>{error}</p><button className="btn btn-ghost" onClick={refresh}>Try again</button></div>}
        {loading ? (
          <div className="card-list" aria-busy="true">{[0, 1, 2, 3].map((i) => <div key={i} className="job-card skeleton" />)}</div>
        ) : shown.length === 0 ? (
          <div className="empty">
            <h3>{jobs.length ? 'No jobs match these filters' : 'No jobs discovered yet'}</h3>
            <p>
              {jobs.length
                ? 'Clear or loosen a filter — jobs with missing details are only hidden by filters you set.'
                : 'Create a search profile, then use “Discover now” or wait for the next scheduled run (08:00 and 20:00 IST).'}
            </p>
            {jobs.length ? <button className="btn btn-secondary" onClick={() => { setFilters(EMPTY); setPosted(0) }}>Clear filters</button> : <button className="btn btn-primary" onClick={() => setManageProfiles(true)}>Create a search profile</button>}
          </div>
        ) : (
          <div className="card-list">
            {shown.map((job) => (
              <JobCard key={job.id} job={job} selected={selected?.id === job.id} onSelect={setSelected} onToggleSave={(j) => void toggleSave(j)} />
            ))}
            {more && <button className="btn btn-secondary load-more" onClick={() => void load(jobs.length)}>Load more jobs</button>}
          </div>
        )}
      </section>

      {selected && wide && <div className="discover-detail">{detail}</div>}
      {selected && !wide && detail}
      {wide && !selected && (
        <div className="discover-detail discover-placeholder">
          <p className="muted">Select a job to see its description, fit explanation and actions.</p>
        </div>
      )}

      {reviewDuplicates && (
        <div className="modal-overlay" onClick={() => setReviewDuplicates(false)}>
          <div className="modal" role="dialog" aria-modal="true" aria-label="Possible duplicates" onClick={(e) => e.stopPropagation()}>
            <div className="modal-head"><h2>Possible duplicates</h2><button className="icon-btn" aria-label="Close" onClick={() => setReviewDuplicates(false)}>×</button></div>
            <DuplicateReview onChanged={refresh} />
          </div>
        </div>
      )}

      {manageProfiles && (
        <div className="modal-overlay" onClick={() => setManageProfiles(false)}>
          <div className="modal" role="dialog" aria-modal="true" aria-label="Search profiles" onClick={(e) => e.stopPropagation()}>
            <div className="modal-head"><h2>Search profiles</h2><button className="icon-btn" aria-label="Close" onClick={() => setManageProfiles(false)}>×</button></div>
            <ScopeSources />
            <SearchProfiles
              onJobsChanged={refresh}
              onProfilesChanged={setProfiles}
              onShowJobs={(id) => {
                setProfileId(id)
                setManageProfiles(false)
              }}
            />
          </div>
        </div>
      )}
    </div>
  )
}
