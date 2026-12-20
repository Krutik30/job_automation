import { useCallback, useEffect, useState, type KeyboardEvent } from 'react'
import {
  createSearchProfile, deleteSearchProfile, duplicateSearchProfile, getCareerDefaults, getSearchRun, listSearchProfiles,
  listSearchRuns, runSearchProfile, sourceName, updateSearchProfile,
  type CareerDefaults, type DiscoveryScope, type EmploymentType, type ProfileSkill, type SearchProfile, type SearchProfileInput, type SearchRun,
  type SkillClassification,
} from '../api/jobs'
import './SearchProfiles.css'

interface Props {
  /** Reload the Job Inbox (after a profile search saved jobs). */
  onJobsChanged: () => void | Promise<void>
  /** Profiles loaded/changed (the inbox uses them for its profile filter). */
  onProfilesChanged?: (profiles: SearchProfile[]) => void
  /** Show only the jobs a profile found in the inbox. */
  onShowJobs?: (profileId: string) => void
}

const FEEDS = ['remotive', 'jobicy', 'remoteok']
const WORK_MODES = [['remote', 'Remote'], ['hybrid', 'Hybrid'], ['onsite', 'On-site']] as const
const EMPLOYMENT: Array<[EmploymentType, string]> = [['full_time', 'Full-time'], ['contract', 'Contract'], ['part_time', 'Part-time'], ['internship', 'Internship']]
const CLASSIFICATIONS: Array<[SkillClassification, string]> = [
  ['demonstrated', 'Demonstrated'], ['needs_strengthening', 'Used, needs strengthening'], ['learning', 'Currently learning'], ['interested', 'Interested in learning'],
]
const TITLE_PRESETS = ['Backend Engineer', 'Software Engineer', 'Full Stack Developer', 'Data Engineer']
const DOMAIN_PRESETS = ['Healthcare IT', 'Fintech', 'SaaS', 'Enterprise Software', 'Data Engineering']
// Matched with Indian city aliases on the backend (jobs/locations.rs), e.g. Bangalore = Bengaluru.
const LOCATION_PRESETS = ['India', 'Remote', 'Bengaluru', 'Chennai', 'Hyderabad', 'Pune', 'Mumbai', 'Delhi NCR', 'Noida', 'Gurugram', 'Ahmedabad']
const INTERVALS = [[6, 'Every 6 hours'], [12, 'Twice a day (every 12 hours)'], [24, 'Daily'], [48, 'Every 2 days'], [168, 'Weekly']] as const
const RUN_POLL_MS = 2000

function emptyInput(): SearchProfileInput {
  return {
    name: '', description: '', enabled: true, job_titles: [], title_synonyms: [], include_keywords: [], exact_phrases: [],
    exclude_keywords: [], skills: [], domain_tags: [], locations: [], work_modes: [], employment_types: [],
    experience_mode: 'any', min_experience_years: null, max_experience_years: null, salary_min: null, salary_currency: 'INR',
    preferred_companies: [], excluded_companies: [], enabled_sources: [...FEEDS], max_results_per_source: 50,
    max_age_days: 30, auto_analyze: true, schedule_enabled: false, schedule_interval_hours: 12,
    discovery_scope: 'india',
  }
}

function toInput(p: SearchProfile): SearchProfileInput {
  return {
    name: p.name, description: p.description ?? '', enabled: p.enabled, job_titles: p.job_titles, title_synonyms: p.title_synonyms,
    include_keywords: p.include_keywords, exact_phrases: p.exact_phrases, exclude_keywords: p.exclude_keywords,
    skills: p.skills.map(s => ({ name: s.name, category: s.category ?? null, classification: s.classification })),
    domain_tags: p.domain_tags, locations: p.locations, work_modes: p.work_modes, employment_types: p.employment_types,
    experience_mode: p.experience_mode, min_experience_years: p.min_experience_years ?? null, max_experience_years: p.max_experience_years ?? null,
    salary_min: p.salary_min ?? null, salary_currency: p.salary_currency ?? 'INR', preferred_companies: p.preferred_companies,
    excluded_companies: p.excluded_companies, enabled_sources: p.enabled_sources, max_results_per_source: p.max_results_per_source,
    max_age_days: p.max_age_days, auto_analyze: p.auto_analyze, schedule_enabled: p.schedule_enabled, schedule_interval_hours: p.schedule_interval_hours,
    discovery_scope: p.discovery_scope ?? 'all',
  }
}

/** Request body: salary currency only travels with a minimum salary. */
function payload(input: SearchProfileInput): SearchProfileInput {
  return { ...input, salary_currency: input.salary_min != null ? input.salary_currency : null }
}

const err = (e: unknown, fallback: string) => (e instanceof Error ? e.message : fallback)
const when = (d?: string | null) => (d ? new Date(d).toLocaleString() : '—')
const toggle = <T,>(list: T[], value: T) => (list.includes(value) ? list.filter(v => v !== value) : [...list, value])
const addUnique = (list: string[], value: string) =>
  value.trim() && !list.some(v => v.toLowerCase() === value.trim().toLowerCase()) ? [...list, value.trim()] : list

/** Chip list editor: type and press Enter or comma; presets add one click. */
function ListField({ label, hint, values, onChange, placeholder, presets }: {
  label: string; hint?: string; values: string[]; onChange: (v: string[]) => void; placeholder?: string; presets?: readonly string[]
}) {
  const [draft, setDraft] = useState('')
  const commit = () => {
    const parts = draft.split(',').map(p => p.trim()).filter(Boolean)
    if (parts.length) onChange(parts.reduce(addUnique, values))
    setDraft('')
  }
  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Enter' || e.key === ',') { e.preventDefault(); commit() }
    else if (e.key === 'Backspace' && !draft && values.length) onChange(values.slice(0, -1))
  }
  return <div className="sp-field">
    <span className="sp-label">{label}</span>
    <div className="sp-chips">
      {values.map(v => <span key={v} className="sp-chip">{v}<button type="button" aria-label={`Remove ${v}`} onClick={() => onChange(values.filter(x => x !== v))}>×</button></span>)}
      <input value={draft} onChange={e => setDraft(e.target.value)} onKeyDown={onKey} onBlur={commit} placeholder={placeholder ?? 'Type and press Enter'} aria-label={label} />
    </div>
    {presets && <div className="sp-presets">{presets.filter(p => !values.some(v => v.toLowerCase() === p.toLowerCase())).map(p =>
      <button key={p} type="button" onClick={() => onChange(addUnique(values, p))}>+ {p}</button>)}</div>}
    {hint && <small>{hint}</small>}
  </div>
}

function ProfileForm({ initial, editing, busy, onSave, onCancel }: {
  initial: SearchProfileInput; editing: boolean; busy: boolean
  onSave: (input: SearchProfileInput) => void; onCancel: () => void
}) {
  const [f, setF] = useState<SearchProfileInput>(initial)
  const [career, setCareer] = useState<CareerDefaults | null>(null)
  const [careerError, setCareerError] = useState('')
  const [skillName, setSkillName] = useState('')
  const [skillClass, setSkillClass] = useState<SkillClassification>('demonstrated')
  const set = <K extends keyof SearchProfileInput>(key: K, value: SearchProfileInput[K]) => setF(p => ({ ...p, [key]: value }))

  useEffect(() => { getCareerDefaults().then(setCareer).catch(e => setCareerError(err(e, 'Could not load your career profile'))) }, [])

  const careerNames = (career?.skills ?? []).map(s => s.name.toLowerCase())
  const addSkill = (name: string, classification: SkillClassification, category?: string | null) => setF(p =>
    p.skills.some(s => s.name.toLowerCase() === name.trim().toLowerCase()) || !name.trim() ? p
      : { ...p, skills: [...p.skills, { name: name.trim(), classification, category: category ?? null }] })
  const setSkill = (i: number, patch: Partial<ProfileSkill>) => setF(p => ({ ...p, skills: p.skills.map((s, n) => (n === i ? { ...s, ...patch } : s)) }))
  const num = (v: string) => (v.trim() === '' ? null : Number(v))

  return <form className="sp-form" onSubmit={e => { e.preventDefault(); onSave(payload(f)) }}>
    <div className="sp-form-head"><h3>{editing ? `Edit “${initial.name}”` : 'New search profile'}</h3>
      <button type="button" className="jobs-quiet" onClick={onCancel}>Cancel</button></div>
    {careerError && <p className="sp-note">{careerError}</p>}

    <fieldset><legend>Profile</legend>
      <div className="sp-grid">
        <label className="sp-field">Name *<input required maxLength={100} value={f.name} onChange={e => set('name', e.target.value)} placeholder="e.g. Backend Engineer – India" /></label>
        <label className="sp-check"><input type="checkbox" checked={f.enabled} onChange={e => set('enabled', e.target.checked)} /> Enabled (disabled profiles are never run by the schedule)</label>
        <label className="sp-field sp-wide">Description<textarea rows={2} maxLength={1000} value={f.description ?? ''} onChange={e => set('description', e.target.value)} /></label>
      </div>
    </fieldset>

    <fieldset><legend>Roles</legend>
      <ListField label="Job titles" values={f.job_titles} onChange={v => set('job_titles', v)} presets={TITLE_PRESETS}
        hint="A job matches a title when every word of the title appears in the job title (“Backend Engineer” matches “Software Engineer, Backend”)." />
      {career && career.recent_titles.length > 0 && <div className="sp-presets"><span>From your work history:</span>{career.recent_titles.map(t =>
        <button key={t} type="button" onClick={() => set('job_titles', addUnique(f.job_titles, t))}>+ {t}</button>)}</div>}
      <ListField label="Alternative titles / synonyms" values={f.title_synonyms} onChange={v => set('title_synonyms', v)} placeholder="e.g. Server-side Engineer, API Developer" />
    </fieldset>

    <fieldset><legend>Keywords</legend>
      <ListField label="Include keywords" values={f.include_keywords} onChange={v => set('include_keywords', v)} placeholder="e.g. rust, microservices"
        hint="Whole-word match in the title, tags or description. A job must match at least one title, include keyword or exact phrase." />
      <ListField label="Exact phrases" values={f.exact_phrases} onChange={v => set('exact_phrases', v)} placeholder="e.g. healthcare interoperability" hint="Matched verbatim (case-insensitive) in the title or description." />
      <ListField label="Exclude keywords (job title)" values={f.exclude_keywords} onChange={v => set('exclude_keywords', v)} placeholder="e.g. principal, intern" />
      <p className="sp-hint">Feeds are queried server-side with up to 3 terms (titles first); with more terms each feed is fetched once and filtered locally.</p>
    </fieldset>

    <fieldset><legend>Skills</legend>
      <p className="sp-hint">Skills here are search terms. Only <b>demonstrated</b> skills that are also in your career profile can appear as resume claims; learning and interest skills are used for discovery and learning recommendations only.</p>
      {f.skills.length > 0 && <table className="sp-skills"><tbody>{f.skills.map((s, i) => <tr key={s.name}>
        <td><b>{s.name}</b>{s.classification === 'demonstrated' && career && !careerNames.includes(s.name.toLowerCase()) &&
          <small className="sp-warn"> Not in your career skills — add it under My Profile to use it in resumes.</small>}</td>
        <td><select aria-label={`Classification of ${s.name}`} value={s.classification} onChange={e => setSkill(i, { classification: e.target.value as SkillClassification })}>
          {CLASSIFICATIONS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></td>
        <td><input aria-label={`Category of ${s.name}`} value={s.category ?? ''} placeholder="Category" onChange={e => setSkill(i, { category: e.target.value || null })} /></td>
        <td><button type="button" className="jobs-quiet" onClick={() => set('skills', f.skills.filter((_, n) => n !== i))}>Remove</button></td>
      </tr>)}</tbody></table>}
      <div className="sp-inline">
        <input value={skillName} onChange={e => setSkillName(e.target.value)} placeholder="Skill, e.g. Kubernetes" aria-label="New skill"
          onKeyDown={e => { if (e.key === 'Enter') { e.preventDefault(); addSkill(skillName, skillClass); setSkillName('') } }} />
        <select aria-label="New skill classification" value={skillClass} onChange={e => setSkillClass(e.target.value as SkillClassification)}>
          {CLASSIFICATIONS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select>
        <button type="button" className="jobs-secondary" onClick={() => { addSkill(skillName, skillClass); setSkillName('') }}>Add skill</button>
        {career && career.skills.length > 0 && <button type="button" className="jobs-secondary"
          onClick={() => career.skills.forEach(s => addSkill(s.name, 'demonstrated', s.category))}>Add my {career.skills.length} career skills as demonstrated</button>}
      </div>
      <ListField label="Industry / domain tags" values={f.domain_tags} onChange={v => set('domain_tags', v)} presets={DOMAIN_PRESETS}
        hint="Recorded when a job mentions them; not a filter." />
    </fieldset>

    <fieldset><legend>Location and work mode</legend>
      <ListField label="Locations" values={f.locations} onChange={v => set('locations', v)} presets={LOCATION_PRESETS}
        hint="A job passes when its location mentions one of these. Jobs with no location, or located “Remote”, “Worldwide”, “Anywhere” or “Global”, always pass." />
      <div className="sp-checks">{WORK_MODES.map(([v, l]) => <label key={v} className="sp-check">
        <input type="checkbox" checked={f.work_modes.includes(v)} onChange={() => set('work_modes', toggle(f.work_modes, v))} /> {l}</label>)}
        <small>None selected = any. Jobs with an unknown work mode always pass.</small></div>
    </fieldset>

    <fieldset><legend>Experience and employment</legend>
      <div className="sp-checks">
        {([['any', 'Any experience'], ['profile', `From my career profile${career?.total_years != null ? ` (${career.total_years} yrs)` : ''}`], ['manual', 'Set manually']] as const).map(([v, l]) =>
          <label key={v} className="sp-check"><input type="radio" name="experience_mode" checked={f.experience_mode === v} onChange={() => set('experience_mode', v)} /> {l}</label>)}
      </div>
      {f.experience_mode === 'profile' && <small className="sp-hint">{career?.total_years != null
        ? `Hides jobs that ask for more than ${career.total_years + 1} years (your dated history + 1).`
        : 'Your career profile has no dated work history yet, so no experience filter is applied.'}</small>}
      {f.experience_mode === 'manual' && <div className="sp-grid">
        <label className="sp-field">Minimum years the job asks for<input type="number" min={0} max={50} step={0.5} value={f.min_experience_years ?? ''} onChange={e => set('min_experience_years', num(e.target.value))} /></label>
        <label className="sp-field">Maximum years the job asks for<input type="number" min={0} max={50} step={0.5} value={f.max_experience_years ?? ''} onChange={e => set('max_experience_years', num(e.target.value))} /></label>
      </div>}
      <small className="sp-hint">Experience is read from the job description; jobs that state no years always pass.</small>
      <div className="sp-checks">{EMPLOYMENT.map(([v, l]) => <label key={v} className="sp-check">
        <input type="checkbox" checked={f.employment_types.includes(v)} onChange={() => set('employment_types', toggle(f.employment_types, v))} /> {l}</label>)}
        <small>None selected = any. Jobs with an unknown type always pass.</small></div>
      <div className="sp-grid">
        <label className="sp-field">Minimum annual salary<input type="number" min={0} step={1000} value={f.salary_min ?? ''} onChange={e => set('salary_min', num(e.target.value))} placeholder="Optional" /></label>
        <label className="sp-field">Currency<input maxLength={10} value={f.salary_currency ?? ''} onChange={e => set('salary_currency', e.target.value.toUpperCase())} placeholder="INR" /></label>
      </div>
      <small className="sp-hint">Only jobs that state a salary in the same currency are compared; jobs without a salary always pass.</small>
    </fieldset>

    <fieldset><legend>Companies</legend>
      <ListField label="Preferred companies" values={f.preferred_companies} onChange={v => set('preferred_companies', v)} hint="Highlighted on matched jobs; not a filter." />
      <ListField label="Excluded companies" values={f.excluded_companies} onChange={v => set('excluded_companies', v)} />
    </fieldset>

    <fieldset><legend>Discovery scope</legend>
      <label className="sp-field">Where to look
        <select value={f.discovery_scope ?? 'india'} onChange={e => set('discovery_scope', e.target.value as DiscoveryScope)}>
          <option value="india">India — Indian employers, ATS boards, India-focused queries, remote within India</option>
          <option value="global">Global — international remote boards and other countries</option>
          <option value="all">All jobs — both</option>
        </select>
      </label>
      <p className="muted small">A remote job is only treated as India when the posting says so. Jobs without a location are kept and shown under All jobs.</p>
    </fieldset>

    <fieldset><legend>Sources, freshness and analysis</legend>
      <div className="sp-checks">{FEEDS.map(s => <label key={s} className="sp-check">
        <input type="checkbox" checked={f.enabled_sources.includes(s)} onChange={() => set('enabled_sources', toggle(f.enabled_sources, s))} /> {sourceName(s)}</label>)}</div>
      <div className="sp-grid">
        <label className="sp-field">Max results per source<input type="number" min={1} max={500} value={f.max_results_per_source} onChange={e => set('max_results_per_source', Number(e.target.value))} /></label>
        <label className="sp-field">Ignore jobs older than (days)<input type="number" min={1} max={365} value={f.max_age_days} onChange={e => set('max_age_days', Number(e.target.value))} /></label>
      </div>
      <label className="sp-check"><input type="checkbox" checked={f.auto_analyze} onChange={e => set('auto_analyze', e.target.checked)} /> Queue new and changed jobs for Ollama fit analysis</label>
    </fieldset>

    <fieldset><legend>Schedule</legend>
      <label className="sp-check"><input type="checkbox" checked={f.schedule_enabled} onChange={e => set('schedule_enabled', e.target.checked)} /> Run automatically</label>
      {f.schedule_enabled && <label className="sp-field">Interval<select value={f.schedule_interval_hours} onChange={e => set('schedule_interval_hours', Number(e.target.value))}>
        {INTERVALS.map(([h, l]) => <option key={h} value={h}>{l}</option>)}</select></label>}
      <small className="sp-hint">Schedules run only while the backend is running on this computer. A run missed while it was stopped happens once after it starts again. The first scheduled run is one interval after saving; use “Run now” for an immediate search.</small>
    </fieldset>

    <div className="sp-form-actions"><button className="jobs-primary" disabled={busy}>{busy ? 'Saving…' : editing ? 'Save profile' : 'Create profile'}</button></div>
  </form>
}

function runLabel(status?: string | null) {
  switch (status) {
    case 'running': return 'Running…'
    case 'completed': return 'Last run completed'
    case 'partial': return 'Last run: some sources failed'
    case 'failed': return 'Last run failed'
    default: return 'Never run'
  }
}

export default function SearchProfiles({ onJobsChanged, onProfilesChanged, onShowJobs }: Props) {
  const [profiles, setProfiles] = useState<SearchProfile[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [form, setForm] = useState<{ id: string | null; input: SearchProfileInput } | null>(null)
  const [busy, setBusy] = useState('')
  const [activeRun, setActiveRun] = useState<SearchRun | null>(null)
  const [historyFor, setHistoryFor] = useState<string | null>(null)
  const [history, setHistory] = useState<SearchRun[]>([])

  const load = useCallback(async () => {
    try {
      const list = await listSearchProfiles()
      setProfiles(list)
      onProfilesChanged?.(list)
    } catch (e) { setError(err(e, 'Could not load search profiles')) } finally { setLoading(false) }
  }, [onProfilesChanged])

  useEffect(() => { void load() }, [load])

  // Follow a profile run until fetching and saving finish.
  useEffect(() => {
    if (!activeRun || activeRun.status !== 'running') return
    const t = window.setTimeout(async () => {
      try {
        const next = await getSearchRun(activeRun.id)
        setActiveRun(next)
        if (next.status !== 'running') {
          void onJobsChanged()
          void load()
          if (historyFor && next.profile_id === historyFor) setHistory(await listSearchRuns(historyFor))
        }
      } catch (e) { setError(err(e, 'Could not read search progress')) }
    }, RUN_POLL_MS)
    return () => window.clearTimeout(t)
  }, [activeRun, onJobsChanged, load, historyFor])

  async function act(label: string, fn: () => Promise<void>, done?: string) {
    setBusy(label); setError(''); setNotice('')
    try { await fn(); if (done) setNotice(done) } catch (e) { setError(err(e, `${label} failed`)) } finally { setBusy('') }
  }

  const save = (input: SearchProfileInput) => act('Saving', async () => {
    if (form?.id) await updateSearchProfile(form.id, input)
    else await createSearchProfile(input)
    setForm(null)
    await load()
  }, 'Search profile saved.')

  const setEnabled = (p: SearchProfile, enabled: boolean) =>
    act(enabled ? 'Enabling' : 'Disabling', async () => { await updateSearchProfile(p.id, { ...toInput(p), enabled }); await load() })

  const remove = (p: SearchProfile) => {
    if (!window.confirm(`Delete the search profile “${p.name}”? Jobs it found stay in your inbox and its run history is kept.`)) return
    void act('Deleting', async () => { await deleteSearchProfile(p.id); if (historyFor === p.id) setHistoryFor(null); await load() }, 'Search profile deleted.')
  }

  const run = (p: SearchProfile) => act('Starting search', async () => {
    const started = await runSearchProfile(p.id)
    setActiveRun(started)
    if (started.notice) setNotice(started.notice)
  })

  const showHistory = (p: SearchProfile) => {
    if (historyFor === p.id) { setHistoryFor(null); return }
    setHistoryFor(p.id); setHistory([])
    listSearchRuns(p.id).then(setHistory).catch(e => setError(err(e, 'Could not load search history')))
  }

  const running = activeRun?.status === 'running'

  return <section className="sp-panel" id="search-profiles" aria-live="polite">
    <div className="sp-head">
      <div><strong>Search profiles</strong>
        <span>Independent, named searches (e.g. Backend Engineer, Data Engineer) with their own titles, skills, locations, filters and schedule. They save into this inbox.</span></div>
      {!form && <button type="button" className="jobs-primary" onClick={() => setForm({ id: null, input: emptyInput() })}>＋ New profile</button>}
    </div>

    {error && <div className="alert alert-error" role="alert"><strong>Search profiles</strong><p>{error}</p></div>}
    {notice && <div className="alert alert-success" role="status"><p>{notice}</p></div>}
    {busy && <p className="sp-busy">{busy}…</p>}
    {activeRun && <p className={`sp-run run-${activeRun.status}`}>
      {activeRun.profile_name ?? 'Search'}: {activeRun.status === 'running' ? 'searching sources…'
        : `${activeRun.status === 'partial' ? 'completed with source errors' : activeRun.status} — ${activeRun.inserted} new, ${activeRun.updated} updated, ${activeRun.unchanged + activeRun.duplicates} already saved, ${activeRun.skipped} filtered out`}
      {activeRun.sources_failed.length > 0 && ` (failed: ${activeRun.sources_failed.map(f => f.name).join(', ')})`}
    </p>}

    {form && <ProfileForm key={form.id ?? 'new'} initial={form.input} editing={!!form.id} busy={busy === 'Saving'} onSave={input => void save(input)} onCancel={() => setForm(null)} />}

    {loading ? <p className="sp-hint">Loading search profiles…</p> : profiles.length === 0 && !form ? <div className="sp-empty">
      <p>No search profiles yet. Create one per kind of role you want; the quick search below keeps working as before.</p>
    </div> : <div className="sp-list">{profiles.map(p => <article key={p.id} className={`sp-card ${p.enabled ? '' : 'off'}`}>
      <div className="sp-card-main">
        <h4>{p.name} {!p.enabled && <span className="sp-badge">Disabled</span>}{p.schedule_enabled && p.enabled && <span className="sp-badge on">Scheduled</span>}</h4>
        {p.description && <p className="sp-desc">{p.description}</p>}
        <p className="sp-summary">{[...p.job_titles, ...p.title_synonyms].join(', ') || p.include_keywords.join(', ') || p.exact_phrases.join(', ')}</p>
        <div className="sp-tags">
          {p.locations.slice(0, 4).map(l => <span key={`l-${l}`}>{l}</span>)}
          {p.work_modes.map(m => <span key={`m-${m}`}>{m}</span>)}
          {p.employment_types.map(t => <span key={`t-${t}`}>{t.replace('_', '-')}</span>)}
          {p.skills.filter(s => s.classification === 'demonstrated').slice(0, 5).map(s => <span key={`s-${s.name}`} className="skill">{s.name}</span>)}
          {p.skills.filter(s => s.classification === 'learning' || s.classification === 'interested').slice(0, 3).map(s => <span key={`x-${s.name}`} className="learning">{s.name} · {s.classification}</span>)}
        </div>
        <p className="sp-meta">
          {runLabel(p.last_run_status)}{p.last_run_at ? ` · ${when(p.last_run_at)}` : ''} · {p.matched_jobs} matched job{p.matched_jobs === 1 ? '' : 's'}
          {` · ${p.discovery_scope === 'global' ? 'Global' : p.discovery_scope === 'all' ? 'All jobs' : 'India'}`}
          {p.schedule_enabled ? ` · every ${p.schedule_interval_hours} h${p.enabled ? `, next ${when(p.next_run_at)}` : ' (paused)'}` : ' · not scheduled'}
        </p>
      </div>
      <div className="sp-actions">
        <button type="button" className="jobs-primary" disabled={!!busy || running} onClick={() => void run(p)}>{running && activeRun?.profile_id === p.id ? 'Running…' : 'Run now'}</button>
        {onShowJobs && <button type="button" className="jobs-secondary" disabled={p.matched_jobs === 0} onClick={() => onShowJobs(p.id)}>Show jobs</button>}
        <button type="button" className="jobs-quiet" onClick={() => showHistory(p)}>{historyFor === p.id ? 'Hide history' : 'History'}</button>
        <button type="button" className="jobs-quiet" disabled={!!busy} onClick={() => setForm({ id: p.id, input: toInput(p) })}>Edit</button>
        <button type="button" className="jobs-quiet" disabled={!!busy} onClick={() => void act('Duplicating', async () => { await duplicateSearchProfile(p.id); await load() }, 'Copy created (not scheduled).')}>Duplicate</button>
        <button type="button" className="jobs-quiet" disabled={!!busy} onClick={() => void setEnabled(p, !p.enabled)}>{p.enabled ? 'Disable' : 'Enable'}</button>
        <button type="button" className="jobs-quiet danger" disabled={!!busy} onClick={() => remove(p)}>Delete</button>
      </div>
      {historyFor === p.id && <div className="sp-history">
        {history.length === 0 ? <p className="sp-hint">No runs yet.</p> : <table><thead><tr><th>Started</th><th>Trigger</th><th>Status</th><th>New</th><th>Updated</th><th>Already saved</th><th>Filtered</th><th>Source errors</th></tr></thead>
          <tbody>{history.map(r => <tr key={r.id}><td>{when(r.started_at)}</td><td>{r.trigger}</td><td><span className={`run-pill run-${r.status}`}>{r.status}</span></td>
            <td>{r.inserted}</td><td>{r.updated}</td><td>{r.unchanged + r.duplicates}</td><td>{r.skipped}</td>
            <td>{r.sources_failed.map(f => `${f.name}: ${f.error}`).join('; ') || '—'}</td></tr>)}</tbody></table>}
      </div>}
    </article>)}</div>}
  </section>
}
