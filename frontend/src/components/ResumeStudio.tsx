import { useCallback, useEffect, useMemo, useState, type ChangeEvent } from 'react'
import { listJobs, type Job } from '../api/jobs'
import { createCareerRecord } from '../api/career'
import {
  analyzeJobDescription, applyImport, approveVersion, confirmClaim, createImport, duplicateVersion, downloadExport, extractImport,
  fileToBase64, generateResume, getImport, getVersion, listImports, listVersions, regenerateSection, saveVersion, statusLabel,
  type Claim, type ImportSummary, type ImportView, type JdAnalysisResponse, type JdProfile, type ResumeContent,
  type ResumeVersion, type Section, type VersionSummary,
} from '../api/resume'
import './ResumeStudio.css'

interface Props {
  /** Job selected from the Job Inbox ("Open in Resume Studio"). */
  requestedJobId: string | null
  /** Changes each time the Job Inbox asks to open a job here. */
  requestToken: number
}

type Tab = 'editor' | 'preview' | 'compare' | 'coverage' | 'story' | 'import'

const month = (d?: string | null) => {
  if (!d) return ''
  const [y, m] = d.split('-').map(Number)
  return new Date(y, (m || 1) - 1, 1).toLocaleString('en', { month: 'short', year: 'numeric' })
}
const range = (s?: string | null, e?: string | null, current = false) =>
  [month(s), current ? 'Present' : month(e)].filter(Boolean).join(' – ')
const err = (e: unknown, fallback: string) => (e instanceof Error ? e.message : fallback)
const exportable = (c: Claim) => c.included && ['verified', 'rewritten', 'user_confirmed'].includes(c.status) && c.text.trim() !== ''

/** Prefix of client-side ids for statements not saved yet (the server assigns real ids). */
const NEW_PREFIX = 'new-'
const isUnsaved = (c: Claim) => c.id === '' || c.id.startsWith(NEW_PREFIX)
let newCounter = 0

function newClaim(): Claim {
  newCounter += 1
  return {
    id: `${NEW_PREFIX}${Date.now()}-${newCounter}`, text: '', original_text: null, suggested_text: null, evidence: [],
    status: 'needs_confirmation', issues: ['Not saved yet. It is checked against your records when you save.'],
    included: true, origin: 'user', decision: 'accepted',
  }
}

function JdDetails({ jd }: { jd: JdProfile }) {
  const list = (items: string[], sep = ', ') => items.join(sep) || '—'
  return <dl>
    <dt>Target role</dt><dd>{jd.target_role} · {jd.seniority} · {jd.role_family}</dd>
    {jd.summary && <><dt>Summary</dt><dd>{jd.summary}</dd></>}
    <dt>Required skills</dt><dd>{list(jd.required_skills)}</dd>
    <dt>Preferred skills</dt><dd>{list(jd.preferred_skills)}</dd>
    <dt>Experience</dt><dd>{jd.required_experience || (jd.min_years ? `${jd.min_years}+ years` : '—')}</dd>
    <dt>Responsibilities</dt><dd>{list(jd.responsibilities, '; ')}</dd>
    <dt>Technologies</dt><dd>{list(jd.technologies)}</dd>
    <dt>Domain knowledge</dt><dd>{list(jd.domain_knowledge)}</dd>
    <dt>Expected achievements</dt><dd>{list(jd.expected_achievements, '; ')}</dd>
    <dt>Mandatory qualifications</dt><dd>{list(jd.mandatory_qualifications, '; ')}</dd>
    <dt>Desirable qualifications</dt><dd>{list(jd.desirable_qualifications, '; ')}</dd>
    <dt>Keywords</dt><dd>{list(jd.keywords)}</dd>
  </dl>
}

/** Apply `fn` to the claim with `id` anywhere in the content (mutates). */
function withClaim(content: ResumeContent, id: string, fn: (c: Claim) => void) {
  if (content.headline.id === id) fn(content.headline)
  content.summary.filter(c => c.id === id).forEach(fn)
  content.experience.forEach(e => e.bullets.filter(c => c.id === id).forEach(fn))
  content.projects.forEach(p => p.bullets.filter(c => c.id === id).forEach(fn))
}

/** Exportable text lines per section, for version comparison. */
function sectionLines(c: ResumeContent): Record<string, string[]> {
  return {
    Headline: exportable(c.headline) ? [c.headline.text] : [],
    Summary: c.summary.filter(exportable).map(x => x.text),
    Skills: c.skills.map(g => `${g.category}: ${g.skills.filter(s => s.included).map(s => s.name).join(', ')}`),
    Experience: c.experience.filter(e => e.included).flatMap(e => [`${e.title} | ${e.company}`, ...e.bullets.filter(exportable).map(b => `• ${b.text}`)]),
    Projects: c.projects.filter(p => p.included).flatMap(p => [p.name, ...p.bullets.filter(exportable).map(b => `• ${b.text}`)]),
    Education: c.education.filter(e => e.included).map(e => [e.degree, e.field_of_study, e.institution].filter(Boolean).join(', ')),
    Certifications: c.certifications.filter(x => x.included).map(x => x.name),
  }
}

function ClaimEditor({ claim, readOnly, busy, onChange, onConfirm }: {
  claim: Claim; readOnly: boolean; busy: boolean
  onChange: (fn: (c: Claim) => void) => void; onConfirm: () => void
}) {
  const [open, setOpen] = useState(false)
  // AI statements flagged unsupported must be reworded by the user first
  // (the server enforces the same rule); unsaved statements have no id yet.
  const canConfirm = !readOnly && !isUnsaved(claim) &&
    (claim.status === 'needs_confirmation' || (claim.status === 'unsupported' && claim.origin === 'user'))
  return <div className={`claim claim-${claim.status} ${claim.included ? '' : 'claim-excluded'}`}>
    <div className="claim-row">
      <input type="checkbox" checked={claim.included} disabled={readOnly || claim.status === 'unsupported'}
        title={claim.status === 'unsupported' ? 'Unsupported statements cannot be included. Edit or confirm it first.' : 'Include in resume'}
        onChange={e => onChange(c => { c.included = e.target.checked })} />
      <textarea value={claim.text} readOnly={readOnly} rows={Math.max(1, Math.ceil(claim.text.length / 95))}
        onChange={e => onChange(c => { c.text = e.target.value })} placeholder="Write a statement…" />
    </div>
    <div className="claim-meta">
      <span className={`claim-badge badge-${claim.status}`}>{statusLabel[claim.status]}</span>
      {claim.origin === 'ai' && claim.decision === 'pending' && <span className="claim-badge badge-ai">AI suggestion</span>}
      <button type="button" className="link" onClick={() => setOpen(o => !o)}>{open ? 'Hide' : 'Evidence'} ({claim.evidence.length})</button>
      {!readOnly && claim.origin === 'ai' && claim.decision === 'pending' && <>
        <button type="button" className="link" onClick={() => onChange(c => { c.decision = 'accepted' })}>Accept</button>
        <button type="button" className="link" onClick={() => onChange(c => {
          c.decision = 'rejected'
          if (c.original_text) { c.text = c.original_text } else { c.included = false }
        })}>Reject{claim.original_text ? ' (restore original)' : ''}</button>
      </>}
      {canConfirm && <button type="button" className="link confirm" disabled={busy} onClick={onConfirm}
        title="Saves this statement to your profile as career evidence and marks it confirmed">I confirm this is true</button>}
      {!readOnly && claim.status === 'unsupported' && claim.origin === 'ai' &&
        <span className="rs-meta">Edit it into your own words and save to re-check it.</span>}
    </div>
    {claim.issues.length > 0 && <ul className="claim-issues">{claim.issues.map((i, n) => <li key={n}>{i}</li>)}</ul>}
    {open && <div className="claim-evidence">
      {claim.original_text && claim.original_text !== claim.text && <p><b>Original wording:</b> {claim.original_text}</p>}
      {claim.evidence.length === 0 ? <p>No saved record supports this statement.</p> : <ul>{claim.evidence.map((e, n) =>
        <li key={n}><span className="ev-kind">{e.kind}</span> {e.label}{e.excerpt ? <q>{e.excerpt}</q> : null}</li>)}</ul>}
    </div>}
  </div>
}

export default function ResumeStudio({ requestedJobId, requestToken }: Props) {
  const [jobs, setJobs] = useState<Job[]>([])
  const [jobId, setJobId] = useState('')
  const [versions, setVersions] = useState<VersionSummary[]>([])
  const [version, setVersion] = useState<ResumeVersion | null>(null)
  const [draft, setDraft] = useState<ResumeContent | null>(null)
  const [dirty, setDirty] = useState(false)
  const [tab, setTab] = useState<Tab>('editor')
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [compareId, setCompareId] = useState('original')
  const [compareVersion, setCompareVersion] = useState<ResumeVersion | null>(null)
  const [answers, setAnswers] = useState<Record<string, string>>({})
  const [jdPreview, setJdPreview] = useState<JdAnalysisResponse | null>(null)

  const readOnly = !version || version.status !== 'draft'

  const showVersion = useCallback((v: ResumeVersion) => {
    setVersion(v)
    setDraft(v.content ? structuredClone(v.content) : null)
    setDirty(false)
  }, [])

  const refreshVersions = useCallback(async (job: string, select?: string) => {
    if (!job) { setVersions([]); return }
    const list = await listVersions(job)
    setVersions(list)
    const target = select ?? list[0]?.id
    if (target) showVersion(await getVersion(target))
    else { setVersion(null); setDraft(null) }
  }, [showVersion])

  const loadJobs = useCallback(() => {
    listJobs().then(setJobs).catch(e => setError(err(e, 'Could not load jobs from the Job Inbox')))
  }, [])

  useEffect(() => { loadJobs() }, [loadJobs])

  useEffect(() => {
    setError(''); setNotice(''); setJdPreview(null); setCompareId('original')
    refreshVersions(jobId).catch(e => setError(err(e, 'Could not load resume versions')))
  }, [jobId, refreshVersions])

  /** Ask before discarding unsaved edits. */
  const canLeave = () => !dirty || window.confirm('You have unsaved changes in this resume. Discard them?')

  const analyzeJd = async () => {
    if (!jobId) return
    setBusy('Analyzing the job description'); setError(''); setNotice('')
    try { setJdPreview(await analyzeJobDescription(jobId)) }
    catch (e) { setError(err(e, 'Job description analysis failed')) } finally { setBusy('') }
  }

  const generate = useCallback(async (job: string) => {
    if (!job) return
    setBusy('Starting generation'); setError(''); setNotice('')
    try {
      const v = await generateResume(job)
      showVersion(v)
      setTab('editor')
      setVersions(await listVersions(job))
    } catch (e) { setError(err(e, 'Generation failed to start')) } finally { setBusy('') }
  }, [showVersion])

  // Job opened from the Job Inbox: select it and show its versions. The user
  // then analyzes / generates explicitly (no automatic generation).
  useEffect(() => {
    if (!requestedJobId || !requestToken) return
    setTab(t => (t === 'import' ? 'editor' : t))
    setJobId(requestedJobId)
    loadJobs()
    document.getElementById('resume')?.scrollIntoView({ behavior: 'smooth' })
  }, [requestedJobId, requestToken, loadJobs])

  // Poll while generating.
  useEffect(() => {
    if (!version || version.status !== 'generating') return
    const t = window.setTimeout(async () => {
      try {
        const next = await getVersion(version.id)
        if (next.status === 'generating') setVersion(next)
        else { showVersion(next); if (next.job_id) setVersions(await listVersions(next.job_id)) }
      } catch (e) { setError(err(e, 'Could not read generation progress')) }
    }, 3000)
    return () => window.clearTimeout(t)
  }, [version, showVersion])

  // Version chosen for comparison.
  useEffect(() => {
    if (compareId === 'original') { setCompareVersion(null); return }
    getVersion(compareId).then(setCompareVersion).catch(e => setError(err(e, 'Could not load version')))
  }, [compareId])

  const update = (fn: (c: ResumeContent) => void) => {
    setDraft(d => { if (!d) return d; const n = structuredClone(d); fn(n); return n })
    setDirty(true)
  }

  async function run(label: string, action: () => Promise<ResumeVersion | void>, done?: string) {
    setBusy(label); setError(''); setNotice('')
    try {
      const v = await action()
      if (v) { showVersion(v); if (v.job_id) setVersions(await listVersions(v.job_id)) }
      if (done) setNotice(done)
    } catch (e) { setError(err(e, `${label} failed`)) } finally { setBusy('') }
  }

  const save = () => version && draft && run('Saving', () => saveVersion(version.id, draft), 'Saved. Edited statements were re-checked against your records.')
  const confirm = (claimId: string) => version && run('Confirming', async () => {
    if (dirty && draft) await saveVersion(version.id, draft)
    return confirmClaim(version.id, claimId)
  }, 'Confirmed and saved to your profile as career evidence.')
  const regenerate = (section: Section, recordId?: string) => version && run(`Regenerating ${section}`, async () => {
    if (dirty && draft) await saveVersion(version.id, draft)
    return regenerateSection(version.id, section, recordId)
  }, 'Section regenerated. Review the new suggestions.')
  const approve = () => version && run('Approving', async () => {
    if (dirty && draft) await saveVersion(version.id, draft)
    return approveVersion(version.id)
  }, 'Approved. This version is now read-only.')
  const duplicate = () => version && run('Copying', () => duplicateVersion(version.id), 'Editable copy created.')

  const selectedJob = jobs.find(j => j.id === jobId)
  const lines = useMemo(() => (draft ? sectionLines(draft) : null), [draft])
  const otherLines = useMemo(() => (compareVersion?.content ? sectionLines(compareVersion.content) : null), [compareVersion])

  const claimProps = (c: Claim) => ({
    claim: c, readOnly, busy: !!busy,
    onChange: (fn: (c: Claim) => void) => update(d => withClaim(d, c.id, fn)),
    onConfirm: () => void confirm(c.id),
  })
  const regenButton = (section: Section, recordId?: string, label = '↻ Regenerate') =>
    !readOnly && <button type="button" className="rs-small" disabled={!!busy} onClick={() => void regenerate(section, recordId)}>{label}</button>

  async function saveAnswer(id: string, question: string) {
    const answer = answers[id]?.trim()
    if (!answer) return
    setBusy('Saving answer'); setError('')
    try {
      await createCareerRecord('evidence', { title: question.slice(0, 190), evidence_type: 'note', description: answer })
      setAnswers(a => ({ ...a, [id]: '' }))
      setNotice('Saved to your profile as career evidence. Regenerate the resume or a section to use it.')
    } catch (e) { setError(err(e, 'Could not save the answer')) } finally { setBusy('') }
  }

  return <section className="resume-studio" id="resume">
    <div className="rs-heading">
      <div>
        <p className="eyebrow">CAREER TOOLS · RESUME STUDIO</p>
        <h1>Resume Studio</h1>
        <p className="subtitle">Tailored, evidence-backed resumes for a specific job. Every statement links to your saved career records.</p>
      </div>
    </div>

    <div className="rs-toolbar">
      <select aria-label="Target job" value={jobId} onChange={e => { if (canLeave()) setJobId(e.target.value) }}>
        <option value="">Select a job from your inbox…</option>
        {jobs.map(j => <option key={j.id} value={j.id}>{j.title} — {j.company}</option>)}
      </select>
      <button type="button" className="rs-small" title="Reload jobs from the Job Inbox" onClick={loadJobs}>↻</button>
      <button type="button" className="rs-secondary" disabled={!jobId || !!busy} onClick={() => void analyzeJd()}>Analyze job description</button>
      <button type="button" className="rs-primary" disabled={!jobId || !!busy || version?.status === 'generating'}
        onClick={() => { if (canLeave()) void generate(jobId) }}>✨ Generate tailored resume</button>
      {versions.length > 0 && <select aria-label="Version" value={version?.id ?? ''}
        onChange={e => { const id = e.target.value; if (canLeave()) void run('Loading', () => getVersion(id)) }}>
        {versions.map(v => <option key={v.id} value={v.id}>v{v.version_number} · {v.status}{v.coverage_score != null ? ` · ${v.coverage_score}% coverage` : ''} · {new Date(v.created_at).toLocaleString()}</option>)}
      </select>}
      <button type="button" className={`rs-tab ${tab === 'import' ? 'active' : ''}`} onClick={() => setTab('import')}>Import existing resume</button>
    </div>

    {busy && <div className="rs-busy"><span className="rs-spinner" />{busy}…</div>}
    {error && <div className="alert alert-error" role="alert"><strong>Something went wrong</strong><p>{error}</p></div>}
    {notice && <div className="alert alert-success" role="status"><p>{notice}</p></div>}

    {tab !== 'import' && jdPreview && jdPreview.job_id === jobId && <div className="rs-jd-preview">
      <div className="rs-section-head">
        <h3>Job description analysis ({jdPreview.analysis.source === 'ai' ? `Ollama ${jdPreview.analysis.model ?? ''}` : 'rules-based'})</h3>
        <button type="button" className="rs-small" onClick={() => setJdPreview(null)}>Hide</button>
      </div>
      {jdPreview.warnings.length > 0 && <ul className="rs-warn-list">{jdPreview.warnings.map((w, i) => <li key={i}>{w}</li>)}</ul>}
      <JdDetails jd={jdPreview.analysis} />
      <p className="rs-hint">Preview only — nothing is saved. Generating a resume analyzes the job again and stores the analysis with that version.</p>
    </div>}

    {tab === 'import' ? <ImportPanel onClose={() => setTab('editor')} /> : !jobId ? <div className="rs-empty">
      <h3>Choose a job</h3><p>Pick a job above, or open a job in the Job Inbox and click <b>Open in Resume Studio</b>.</p>
    </div> : !version ? <div className="rs-empty">
      <h3>No resume for {selectedJob ? `${selectedJob.title} at ${selectedJob.company}` : 'this job'} yet</h3>
      <p>Optionally <b>Analyze job description</b> first, then <b>Generate tailored resume</b>: Ollama (when configured) analyzes the job and your saved career profile and rewrites the wording for this role. Facts (employers, titles, dates) always come from your records; without Ollama the resume is assembled from your saved wording.</p>
    </div> : version.status === 'generating' ? <div className="rs-empty">
      <div className="rs-spinner big" /><h3>Generating v{version.version_number}…</h3><p>{version.progress ?? 'Working'} — local models can take a few minutes.</p>
    </div> : version.status === 'failed' ? <div className="alert alert-error"><strong>Generation failed</strong><p>{version.error}</p></div> : draft && <>
      <div className="rs-version-bar">
        <div>
          <strong>v{version.version_number} · {version.job_title} — {version.job_company}</strong>
          <span className={`rs-status st-${version.status}`}>{version.status}</span>
          <span className="rs-meta">{version.model ? `Ollama ${version.model}` : 'No AI (built from records)'} · {new Date(version.created_at).toLocaleString()}</span>
        </div>
        <div className="rs-actions">
          {!readOnly && <button className="rs-secondary" disabled={!dirty || !!busy} onClick={() => void save()}>{dirty ? 'Save changes' : 'Saved'}</button>}
          {!readOnly && <button className="rs-primary" disabled={!!busy || (!dirty && version.approval_blockers.length > 0)}
            title={dirty ? 'Saves your changes, re-checks them and approves if nothing blocks approval' : version.approval_blockers.join('\n')}
            onClick={() => void approve()}>Approve</button>}
          {readOnly && <button className="rs-secondary" disabled={!!busy} onClick={() => void duplicate()}>Create editable copy</button>}
        </div>
      </div>
      {version.profile_changed && <p className="rs-note">Your career profile changed after this version was generated. Regenerate sections (or the whole resume) to use the latest records.</p>}
      {version.warnings.length > 0 && <details className="rs-warnings"><summary>{version.warnings.length} generation note(s)</summary><ul>{version.warnings.map((w, i) => <li key={i}>{w}</li>)}</ul></details>}
      {!readOnly && version.approval_blockers.length > 0 && <div className="rs-blockers"><b>Before approving:</b><ul>{version.approval_blockers.map((b, i) => <li key={i}>{b}</li>)}</ul></div>}

      <div className="rs-tabs">
        {(['editor', 'preview', 'compare', 'coverage', 'story'] as Tab[]).map(t =>
          <button key={t} className={`rs-tab ${tab === t ? 'active' : ''}`} onClick={() => setTab(t)}>
            {{ editor: 'Editor', preview: 'Preview & export', compare: 'Compare', coverage: `JD coverage${version.coverage ? ` ${version.coverage.score}%` : ''}`, story: 'Career story', import: '' }[t]}
          </button>)}
      </div>

      {tab === 'editor' && <div className="rs-editor">
        <div className="rs-section"><div className="rs-section-head"><h3>Headline</h3>{regenButton('headline')}</div>
          <ClaimEditor {...claimProps(draft.headline)} /></div>

        <div className="rs-section"><div className="rs-section-head"><h3>Professional summary</h3>{regenButton('summary')}</div>
          {draft.summary.map(c => <ClaimEditor key={c.id} {...claimProps(c)} />)}
          {!readOnly && <button type="button" className="link" onClick={() => update(d => { d.summary.push(newClaim()) })}>+ Add sentence</button>}</div>

        <div className="rs-section"><div className="rs-section-head"><h3>Technical skills</h3>{regenButton('skills', undefined, '↻ Re-sync from profile')}</div>
          {draft.skills.map((g, gi) => <div key={g.category} className="rs-skill-group"><b>{g.category}:</b>{g.skills.map((s, si) =>
            <label key={s.source_id + s.name} className={`rs-chip ${s.matches_jd ? 'jd' : ''} ${s.included ? '' : 'off'}`} title={s.matches_jd ? 'Mentioned in the job description' : ''}>
              <input type="checkbox" checked={s.included} disabled={readOnly} onChange={e => update(d => { d.skills[gi].skills[si].included = e.target.checked })} />{s.name}
            </label>)}</div>)}
          <p className="rs-hint">Skills come only from your skills and project technologies. Highlighted skills match the job.</p></div>

        <div className="rs-section"><div className="rs-section-head"><h3>Work experience</h3>{regenButton('experience', undefined, '↻ Regenerate all')}</div>
          {draft.experience.map((e, ei) => <div key={e.record_id} className={`rs-entry ${e.included ? '' : 'off'}`}>
            <div className="rs-entry-head">
              <label><input type="checkbox" checked={e.included} disabled={readOnly} onChange={x => update(d => { d.experience[ei].included = x.target.checked })} />
                <b>{e.title}</b> | {e.company}</label>
              <span className="rs-meta">{[e.location, range(e.start_date, e.end_date, e.is_current)].filter(Boolean).join(' · ')} · relevance {e.relevance}%</span>
              {regenButton('experience', e.record_id)}
            </div>
            {e.bullets.map(b => <ClaimEditor key={b.id} {...claimProps(b)} />)}
            {!readOnly && <button type="button" className="link" onClick={() => update(d => { d.experience[ei].bullets.push(newClaim()) })}>+ Add bullet</button>}
          </div>)}</div>

        <div className="rs-section"><div className="rs-section-head"><h3>Selected projects</h3>{regenButton('projects', undefined, '↻ Regenerate included')}</div>
          {draft.projects.map((p, pi) => <div key={p.record_id} className={`rs-entry ${p.included ? '' : 'off'}`}>
            <div className="rs-entry-head">
              <label><input type="checkbox" checked={p.included} disabled={readOnly} onChange={x => update(d => { d.projects[pi].included = x.target.checked })} />
                <b>{p.name}</b>{p.role ? ` | ${p.role}` : ''}</label>
              <span className="rs-meta">{p.technologies.join(', ')} · relevance {p.relevance}%</span>
              {p.included && regenButton('projects', p.record_id)}
            </div>
            {p.included && p.bullets.map(b => <ClaimEditor key={b.id} {...claimProps(b)} />)}
            {!readOnly && p.included && <button type="button" className="link" onClick={() => update(d => { d.projects[pi].bullets.push(newClaim()) })}>+ Add bullet</button>}
          </div>)}</div>

        <div className="rs-section"><div className="rs-section-head"><h3>Education</h3>{regenButton('education', undefined, '↻ Re-sync')}</div>
          {draft.education.map((e, i) => <label key={e.record_id} className="rs-line"><input type="checkbox" checked={e.included} disabled={readOnly} onChange={x => update(d => { d.education[i].included = x.target.checked })} />
            {[e.degree, e.field_of_study].filter(Boolean).join(' in ')} {e.institution} <span className="rs-meta">{range(e.start_date, e.end_date)}</span></label>)}</div>

        <div className="rs-section"><div className="rs-section-head"><h3>Certifications</h3>{regenButton('certifications', undefined, '↻ Re-sync')}</div>
          {draft.certifications.map((c, i) => <label key={c.record_id} className="rs-line"><input type="checkbox" checked={c.included} disabled={readOnly} onChange={x => update(d => { d.certifications[i].included = x.target.checked })} />
            {c.name}{c.issuer ? ` — ${c.issuer}` : ''} <span className="rs-meta">{month(c.issue_date)}</span></label>)}</div>
      </div>}

      {tab === 'preview' && <div className="rs-preview-wrap">
        <div className="rs-export">
          {dirty && <span className="rs-note">Save your changes before exporting.</span>}
          <button type="button" className={`rs-primary ${dirty ? 'disabled' : ''}`} disabled={dirty} onClick={() => void downloadExport(version.id, 'docx').catch((e) => setError(e instanceof Error ? e.message : 'Export failed'))}>Download DOCX</button>
          <button type="button" className={`rs-primary ${dirty ? 'disabled' : ''}`} disabled={dirty} onClick={() => void downloadExport(version.id, 'pdf').catch((e) => setError(e instanceof Error ? e.message : 'Export failed'))}>Download PDF</button>
          <button type="button" className={`rs-secondary ${dirty ? 'disabled' : ''}`} disabled={dirty} onClick={() => void downloadExport(version.id, 'pdf', true).catch((e) => setError(e instanceof Error ? e.message : 'Export failed'))}>Open PDF preview ↗</button>
        </div>
        <ResumePreview content={draft} />
        <p className="rs-hint">ATS-friendly: single column, standard headings, no tables or graphics. Only verified, rewritten-from-evidence and confirmed statements are exported.</p>
      </div>}

      {tab === 'compare' && <div className="rs-compare">
        <select aria-label="Compare with" value={compareId} onChange={e => setCompareId(e.target.value)}>
          <option value="original">Your saved profile wording (original)</option>
          {versions.filter(v => v.id !== version.id).map(v => <option key={v.id} value={v.id}>v{v.version_number} · {v.status} · {new Date(v.created_at).toLocaleString()}</option>)}
        </select>
        {compareId === 'original' ? <table className="rs-diff"><thead><tr><th>Original (saved records)</th><th>This version</th></tr></thead><tbody>
          {[draft.headline, ...draft.summary, ...draft.experience.flatMap(e => e.bullets), ...draft.projects.flatMap(p => p.bullets)]
            .filter(c => c.text.trim()).map(c => <tr key={c.id} className={c.original_text === c.text ? 'same' : 'changed'}>
              <td>{c.original_text ?? <i>— new statement —</i>}</td>
              <td>{c.text}<span className={`claim-badge badge-${c.status}`}>{statusLabel[c.status]}</span></td></tr>)}
        </tbody></table> : lines && otherLines && <div className="rs-compare-grid">
          {Object.keys(lines).map(section => <div key={section} className="rs-compare-section">
            <h4>{section}</h4>
            <div className="rs-compare-cols">
              <ul>{otherLines[section].map((l, i) => <li key={i} className={lines[section].includes(l) ? '' : 'removed'}>{l}</li>)}</ul>
              <ul>{lines[section].map((l, i) => <li key={i} className={otherLines[section].includes(l) ? '' : 'added'}>{l}</li>)}</ul>
            </div>
          </div>)}
        </div>}
      </div>}

      {tab === 'coverage' && version.coverage && version.jd_analysis && <div className="rs-coverage">
        <div className="rs-score"><b>{version.coverage.score}%</b><span>JD keyword coverage · {version.coverage.required_covered}/{version.coverage.required_total} required · {version.coverage.preferred_covered}/{version.coverage.preferred_total} preferred</span></div>
        <div className="rs-terms">{version.coverage.items.map(i => <span key={i.term} className={`rs-term ${i.in_resume ? 'in' : i.in_profile ? 'can' : 'no'}`}
          title={i.in_resume ? 'In this resume' : i.in_profile ? 'In your profile, not in this resume' : 'No evidence in your profile'}>
          {i.in_resume ? '✓' : i.in_profile ? '⚠' : '✗'} {i.term} <small>{i.importance}</small></span>)}</div>
        {version.coverage.missing_supported.length > 0 && <p><b>In your profile but not in this resume:</b> {version.coverage.missing_supported.join(', ')}. Include related bullets or skills, or regenerate a section.</p>}
        {version.coverage.unsupported_requirements.length > 0 && <p className="rs-gap"><b>Required but not supported by your records (left out):</b> {version.coverage.unsupported_requirements.join(', ')}</p>}
        {version.questions.length > 0 && <div className="rs-questions"><h4>Information needed from you</h4>
          {version.questions.map(q => <div key={q.id} className="rs-question">
            <p><b>{q.question}</b><br /><small>{q.reason}</small></p>
            <textarea rows={2} value={answers[q.id] ?? ''} onChange={e => setAnswers(a => ({ ...a, [q.id]: e.target.value }))} placeholder="Answer only if true. Leave empty otherwise." />
            <button className="rs-small" disabled={!answers[q.id]?.trim() || !!busy} onClick={() => void saveAnswer(q.id, q.question)}>Save to my profile</button>
          </div>)}</div>}
        <details className="rs-jd" open><summary>Job description analysis ({version.jd_analysis.source === 'ai' ? `Ollama ${version.jd_analysis.model ?? ''}` : 'rules'})</summary>
          <JdDetails jd={version.jd_analysis} />
        </details>
      </div>}

      {tab === 'story' && version.story && <div className="rs-story">
        <p className="rs-meta">{version.story.source === 'ai' ? 'Synthesized by Ollama from your records' : 'Built from keyword relevance (Ollama unavailable)'}</p>
        <h3>Positioning: {version.story.positioning}</h3>
        {version.story.narrative && <p>{version.story.narrative}</p>}
        {version.story.progression && <p><b>Progression:</b> {version.story.progression}</p>}
        {version.story.specialization && <p><b>Specialization:</b> {version.story.specialization}</p>}
        <h4>Strongest relevant experience</h4>
        <ol>{version.story.strongest_experiences.map(r => <li key={r.id}><b>{r.label}</b> — {r.why}</li>)}</ol>
        {version.story.relevant_projects.length > 0 && <><h4>Relevant projects</h4><ol>{version.story.relevant_projects.map(r => <li key={r.id}><b>{r.label}</b> — {r.why}</li>)}</ol></>}
        {version.story.connections.length > 0 && <><h4>How your experience connects</h4><ul>{version.story.connections.map((c, i) => <li key={i}>{c.text}</li>)}</ul></>}
      </div>}
    </>}
  </section>
}

function ResumePreview({ content }: { content: ResumeContent }) {
  const h = content.header
  const summary = content.summary.filter(exportable)
  const skills = content.skills.map(g => ({ ...g, skills: g.skills.filter(s => s.included) })).filter(g => g.skills.length)
  const experience = content.experience.filter(e => e.included)
  const projects = content.projects.filter(p => p.included)
  const education = content.education.filter(e => e.included)
  const certs = content.certifications.filter(c => c.included)
  return <article className="rs-page">
    <h2>{h.name}</h2>
    <p className="rs-contact">{[h.location, h.email, h.phone, ...h.links].filter(Boolean).join(' | ')}</p>
    {exportable(content.headline) && <p className="rs-headline">{content.headline.text}</p>}
    {summary.length > 0 && <><h3>Professional Summary</h3><p>{summary.map(c => c.text).join(' ')}</p></>}
    {skills.length > 0 && <><h3>Technical Skills</h3>{skills.map(g => <p key={g.category}><b>{g.category}:</b> {g.skills.map(s => s.name).join(', ')}</p>)}</>}
    {experience.length > 0 && <><h3>Professional Experience</h3>{experience.map(e => <div key={e.record_id} className="rs-page-entry">
      <p className="rs-page-title">{e.title} | {e.company}</p>
      <p className="rs-page-meta">{[e.location, range(e.start_date, e.end_date, e.is_current), e.employment_type].filter(Boolean).join(' | ')}</p>
      <ul>{e.bullets.filter(exportable).map(b => <li key={b.id}>{b.text}</li>)}</ul></div>)}</>}
    {projects.length > 0 && <><h3>Selected Projects</h3>{projects.map(p => <div key={p.record_id} className="rs-page-entry">
      <p className="rs-page-title">{p.name}{p.role ? ` | ${p.role}` : ''}</p>
      <p className="rs-page-meta">{[p.technologies.length ? `Technologies: ${p.technologies.join(', ')}` : '', p.url].filter(Boolean).join(' | ')}</p>
      <ul>{p.bullets.filter(exportable).map(b => <li key={b.id}>{b.text}</li>)}</ul></div>)}</>}
    {education.length > 0 && <><h3>Education</h3>{education.map(e => <div key={e.record_id} className="rs-page-entry">
      <p className="rs-page-title">{[[e.degree, e.field_of_study].filter(Boolean).join(' in '), e.institution].filter(Boolean).join(' | ')}</p>
      <p className="rs-page-meta">{[range(e.start_date, e.end_date), e.grade].filter(Boolean).join(' | ')}</p></div>)}</>}
    {certs.length > 0 && <><h3>Certifications</h3><ul>{certs.map(c => <li key={c.record_id}>{[c.name, c.issuer, month(c.issue_date)].filter(Boolean).join(' | ')}</li>)}</ul></>}
  </article>
}

function ImportPanel({ onClose }: { onClose: () => void }) {
  const [imports, setImports] = useState<ImportSummary[]>([])
  const [current, setCurrent] = useState<ImportView | null>(null)
  const [text, setText] = useState('')
  const [selected, setSelected] = useState<string[]>([])
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')

  const refresh = useCallback(() => listImports().then(setImports).catch(() => undefined), [])
  useEffect(() => { void refresh() }, [refresh])

  async function act(label: string, fn: () => Promise<void>) {
    setBusy(label); setError(''); setNotice('')
    try { await fn() } catch (e) { setError(err(e, `${label} failed`)) } finally { setBusy('') }
  }
  const open = (v: ImportView) => { setCurrent(v); setSelected(v.proposals.filter(p => !p.duplicate_of && p.found_in_text).map(p => p.key)) }

  const upload = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0]
    e.target.value = ''
    if (!file) return
    void act('Uploading', async () => {
      const data_base64 = await fileToBase64(file)
      open(await createImport({ file_name: file.name, content_type: file.type, data_base64 }))
      await refresh()
    })
  }

  return <div className="rs-import">
    <div className="rs-section-head"><h3>Import your existing resume</h3><button className="rs-small" onClick={onClose}>Back to editor</button></div>
    <p className="rs-hint">The original file and text are stored unchanged. Ollama extracts records for your review; nothing is added to your profile until you choose. Existing records are never duplicated.</p>
    {busy && <div className="rs-busy"><span className="rs-spinner" />{busy}…</div>}
    {error && <div className="alert alert-error"><p>{error}</p></div>}
    {notice && <div className="alert alert-success"><p>{notice}</p></div>}
    <div className="rs-import-inputs">
      <label className="rs-secondary">Upload .docx / .txt<input type="file" accept=".docx,.txt,.md,text/plain,application/vnd.openxmlformats-officedocument.wordprocessingml.document" hidden onChange={upload} /></label>
      <span>or paste the text (use this for PDF resumes):</span>
      <textarea rows={5} value={text} onChange={e => setText(e.target.value)} placeholder="Paste your resume text…" />
      <button className="rs-primary" disabled={text.trim().length < 50 || !!busy} onClick={() => void act('Importing', async () => { open(await createImport({ text })); setText(''); await refresh() })}>Import pasted text</button>
    </div>
    {imports.length > 0 && <ul className="rs-import-list">{imports.map(i => <li key={i.id}>
      <button className="link" onClick={() => void act('Loading', async () => open(await getImport(i.id)))}>{i.file_name ?? 'Pasted text'} · {new Date(i.created_at).toLocaleString()} · {i.extraction_status.replace('_', ' ')}</button></li>)}</ul>}
    {current && <div className="rs-import-view">
      <h4>{current.file_name ?? 'Pasted text'} {current.has_file && <small>(original file stored)</small>}</h4>
      <details><summary>Original text (read-only)</summary><pre>{current.original_text}</pre></details>
      <button className="rs-primary" disabled={!!busy} onClick={() => void act('Extracting with Ollama', async () => open(await extractImport(current.id)))}>
        {current.proposals.length ? 'Re-extract with AI' : 'Extract records with AI'}</button>
      {current.extraction_error && <p className="rs-gap">{current.extraction_error}</p>}
      {current.proposals.length > 0 && <>
        <table className="rs-proposals"><tbody>{current.proposals.map(p => <tr key={p.key} className={p.duplicate_of ? 'dup' : ''}>
          <td><input type="checkbox" disabled={!!p.duplicate_of} checked={selected.includes(p.key)}
            onChange={e => setSelected(s => e.target.checked ? [...s, p.key] : s.filter(k => k !== p.key))} /></td>
          <td><span className="ev-kind">{p.kind}</span> {p.label}</td>
          <td>{p.duplicate_of ? 'Already in your profile' : p.found_in_text ? 'Found in resume text' : '⚠ Not found verbatim in the resume — check it'}</td>
        </tr>)}</tbody></table>
        <button className="rs-primary" disabled={!selected.length || !!busy} onClick={() => void act('Adding to profile', async () => {
          const r = await applyImport(current.id, selected)
          open(r.import)
          setNotice(`Added ${r.inserted.length} record(s) to your profile.${r.skipped.length ? ` Skipped: ${r.skipped.join(' ')}` : ''} Reload My Profile to see them.`)
        })}>Add {selected.length} selected to my profile</button>
      </>}
    </div>}
  </div>
}
