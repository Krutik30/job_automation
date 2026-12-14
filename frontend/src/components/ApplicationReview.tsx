import { useCallback, useEffect, useState } from 'react'
import {
  APPLICATION_STATUS_LABEL,
  approveApplication,
  getApplicationPackage,
  markSubmitted,
  openApplicationPage,
  prepareApplication,
  saveApplication,
  withdrawApplication,
  type ApplicationPackage,
} from '../api/applications'
import type { SkillAssessment } from '../api/jobs'
import { downloadExport } from '../api/resume'
import { readable, safeUrl, when } from '../lib/format'

const STEPS = ['preparing', 'ready_for_review', 'approved', 'applying', 'submitted'] as const

const GROUPS: Array<{ key: string; title: string; hint: string }> = [
  { key: 'demonstrated', title: 'Demonstrated', hint: 'Used in a saved experience or project' },
  { key: 'partial', title: 'Partial', hint: 'Listed in skills, education, certifications or evidence only' },
  { key: 'not_evidenced', title: 'Missing evidence', hint: 'No saved record mentions it — not claimed' },
  { key: 'learning', title: 'Learning / interested', hint: 'Never counted as professional experience' },
]

interface Props {
  applicationId: string
  onClose: () => void
  onChanged: () => void
  onOpenResumeStudio: (jobId: string) => void
}

/** One review step for the whole application: job, skill comparison,
 *  tailored resume, cover letter, required details, then approve → open the
 *  employer's page → confirm submission yourself. */
export default function ApplicationReview({ applicationId, onClose, onChanged, onOpenResumeStudio }: Props) {
  const [pkg, setPkg] = useState<ApplicationPackage | null>(null)
  const [letter, setLetter] = useState('')
  const [dirty, setDirty] = useState(false)
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')

  const load = useCallback(async () => {
    try {
      const p = await getApplicationPackage(applicationId)
      setPkg(p)
      setLetter((current) => (dirty ? current : p.application.cover_letter ?? ''))
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load the application')
    }
  }, [applicationId, dirty])

  useEffect(() => {
    void load()
  }, [load])
  // While preparing (analysis / resume generation), refresh every 5 s.
  const preparing = pkg?.application.status === 'preparing' || pkg?.resume?.status === 'generating'
  useEffect(() => {
    if (!preparing) return
    const t = setTimeout(() => void load(), 5000)
    return () => clearTimeout(t)
  }, [preparing, pkg, load])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])

  async function act(name: string, fn: () => Promise<unknown>, message?: string) {
    setBusy(name)
    setError('')
    setNotice('')
    try {
      await fn()
      if (message) setNotice(message)
      await load()
      onChanged()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Action failed')
    } finally {
      setBusy('')
    }
  }

  async function goToApplication() {
    setBusy('open')
    setError('')
    // Open the tab synchronously (popup blockers), then point it at the URL.
    // (`noopener` would make window.open return null, so the opener link is
    // cut manually instead.)
    const tab = window.open('about:blank', '_blank')
    if (tab) tab.opener = null
    try {
      const { apply_url } = await openApplicationPage(applicationId)
      const target = safeUrl(apply_url)
      if (!target) {
        tab?.close()
        throw new Error('This job has no valid web link to apply on.')
      }
      if (tab) tab.location.href = target
      else window.open(target, '_blank', 'noopener,noreferrer')
      setNotice('Application page opened. Submit it there, then come back and confirm.')
      await load()
      onChanged()
    } catch (e) {
      tab?.close()
      setError(e instanceof Error ? e.message : 'Could not open the application page')
    } finally {
      setBusy('')
    }
  }

  const app = pkg?.application
  const skills = pkg?.analysis?.fit_analysis?.skills ?? []
  const byGroup = (key: string) => skills.filter((s: SkillAssessment) => s.status === key)
  const stepIndex = app ? STEPS.indexOf(app.status as (typeof STEPS)[number]) : -1
  const contact = pkg?.required_info.contact ?? {}
  const eligibility = pkg?.required_info.eligibility as { experience?: { min_years?: number | null; statements?: string[] }; education?: string[]; certifications?: string[] } | undefined

  return (
    <div className="modal-overlay" onClick={onClose}>
      <div className="modal review" role="dialog" aria-modal="true" aria-labelledby="review-title" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <div>
            <p className="eyebrow">APPLICATION REVIEW</p>
            <h2 id="review-title">{app ? `${app.job_title} · ${app.job_company}` : 'Loading…'}</h2>
          </div>
          <button className="icon-btn" aria-label="Close" onClick={onClose}>×</button>
        </div>

        <div className="review-body">
          {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
          {notice && <div className="alert alert-success" role="status"><p>{notice}</p></div>}
          {!pkg ? (
            <p className="muted">Loading the application package…</p>
          ) : (
            <>
              <ol className="steps" aria-label="Progress">
                {STEPS.map((s, i) => (
                  <li key={s} className={i < stepIndex ? 'done' : i === stepIndex ? 'current' : ''}>{APPLICATION_STATUS_LABEL[s]}</li>
                ))}
              </ol>
              {app?.status === 'withdrawn' && <p className="muted">This application was withdrawn {when(app.withdrawn_at)}.</p>}
              {app?.status === 'submitted' && (
                <p className="muted">You confirmed submission on {when(app.submitted_at)}. The app cannot verify submissions made on the employer's site.</p>
              )}

              {pkg.blockers.length > 0 && app?.status !== 'submitted' && (
                <section className="review-card warn">
                  <h3>Before you can approve</h3>
                  <ul>{pkg.blockers.map((b) => <li key={b}>{b}</li>)}</ul>
                  {preparing && <p className="muted small">Preparing in the background — this page refreshes automatically.</p>}
                </section>
              )}

              <section className="review-card">
                <h3>Job</h3>
                <p>
                  {pkg.job.location || 'Location not stated'} · {readable(pkg.job.work_arrangement)}
                  {pkg.job.employment_type ? ` · ${pkg.job.employment_type}` : ''}
                  {pkg.job.salary_text ? ` · ${pkg.job.salary_text}` : ''}
                </p>
                <div className="row">
                  {safeUrl(pkg.job.job_url) && <a href={safeUrl(pkg.job.job_url)!} target="_blank" rel="noreferrer">Original posting ↗</a>}
                  {pkg.apply_url && pkg.apply_url !== pkg.job.job_url && <span className="muted small">Apply URL ready</span>}
                </div>
              </section>

              <section className="review-card">
                <h3>
                  Skill comparison{' '}
                  {pkg.analysis?.fit_score != null && <span className="muted">· {pkg.analysis.fit_score}/100 {readable(pkg.analysis.fit_label)}</span>}
                </h3>
                {skills.length === 0 ? (
                  <p className="muted">{pkg.job.analysis_status === 'completed' ? 'The job description lists no recognizable skills.' : 'Analysis in progress…'}</p>
                ) : (
                  <div className="skill-groups">
                    {GROUPS.map((g) => (
                      <div key={g.key}>
                        <h4 title={g.hint}>{g.title} <span className="muted">({byGroup(g.key).length})</span></h4>
                        <ul>
                          {byGroup(g.key).map((s) => (
                            <li key={`${s.importance}-${s.skill}`}>
                              <strong>{s.skill}</strong> <small className="muted">{s.importance}</small>
                              {s.evidence.length > 0 && <div className="muted small">{s.evidence.map((e) => e.label).join('; ')}</div>}
                            </li>
                          ))}
                        </ul>
                      </div>
                    ))}
                  </div>
                )}
              </section>

              <section className="review-card">
                <h3>Tailored resume</h3>
                {pkg.resume ? (
                  <>
                    <p>
                      Version {pkg.resume.version_number} · <strong>{readable(pkg.resume.status)}</strong>
                      {pkg.resume.approval_blockers.length > 0 && ` · ${pkg.resume.approval_blockers.length} item(s) to resolve`}
                    </p>
                    <p className="muted small">Built only from your saved career records. Unsupported statements block approval and are never exported.</p>
                    <div className="row">
                      {pkg.job.id && <button className="btn btn-secondary" onClick={() => onOpenResumeStudio(pkg.job.id)}>Review / edit in Resume Studio</button>}
                      {pkg.resume.status !== 'generating' && (
                        <>
                          <button className="btn btn-ghost" onClick={() => void downloadExport(pkg.resume!.id, 'pdf', true).catch((e) => setError(e instanceof Error ? e.message : 'Export failed'))}>Preview PDF</button>
                          <button className="btn btn-ghost" onClick={() => void downloadExport(pkg.resume!.id, 'docx').catch((e) => setError(e instanceof Error ? e.message : 'Export failed'))}>Download DOCX</button>
                        </>
                      )}
                    </div>
                  </>
                ) : (
                  <>
                    <p className="muted">{app?.prepare_error ?? 'No tailored resume yet.'}</p>
                    <button className="btn btn-secondary" disabled={busy === 'prepare'} onClick={() => pkg.job.id && void act('prepare', () => prepareApplication(pkg.job.id), 'Preparation restarted')}>
                      Retry preparation
                    </button>
                  </>
                )}
              </section>

              <section className="review-card">
                <h3>Cover letter draft</h3>
                <p className="muted small">Generated only from your profile and demonstrated skills. Edit it freely; nothing is sent automatically.</p>
                <textarea
                  rows={10}
                  value={letter}
                  disabled={app?.status === 'submitted' || app?.status === 'withdrawn'}
                  onChange={(e) => {
                    setLetter(e.target.value)
                    setDirty(true)
                  }}
                  placeholder={preparing ? 'The draft appears when the resume and analysis are ready.' : 'Write a cover letter (optional).'}
                />
                <div className="row">
                  <button className="btn btn-secondary" disabled={!dirty || busy === 'save'} onClick={() => void act('save', async () => { await saveApplication(applicationId, letter); setDirty(false) }, 'Cover letter saved')}>Save cover letter</button>
                  <button className="btn btn-ghost" onClick={() => void navigator.clipboard?.writeText(letter)}>Copy</button>
                </div>
              </section>

              <section className="review-card">
                <h3>Details the application may ask for</h3>
                <dl className="info-list">
                  {Object.entries(contact).map(([k, v]) => (
                    <div key={k}>
                      <dt>{readable(k)}</dt>
                      <dd>{v} <button className="btn-link" onClick={() => void navigator.clipboard?.writeText(v)}>Copy</button></dd>
                    </div>
                  ))}
                  {eligibility?.experience?.statements?.length ? <div><dt>Experience asked</dt><dd>{eligibility.experience.statements.join(' · ')}</dd></div> : null}
                  {eligibility?.education?.length ? <div><dt>Education asked</dt><dd>{eligibility.education.join(' · ')}</dd></div> : null}
                  {eligibility?.certifications?.length ? <div><dt>Certifications asked</dt><dd>{eligibility.certifications.join(' · ')}</dd></div> : null}
                </dl>
                {(pkg.required_info.questions_to_prepare?.length ?? 0) > 0 && (
                  <>
                    <h4>Prepare answers for</h4>
                    <ul>{pkg.required_info.questions_to_prepare!.map((q) => <li key={q}>{q}</li>)}</ul>
                  </>
                )}
              </section>
            </>
          )}
        </div>

        {app && (
          <div className="review-actions">
            {(app.status === 'ready_for_review' || app.status === 'preparing') && (
              <button
                className="btn btn-primary"
                disabled={busy === 'approve' || pkg!.blockers.length > 0 || dirty}
                title={dirty ? 'Save the cover letter first' : undefined}
                onClick={() => void act('approve', () => approveApplication(applicationId), 'Approved. You can now go to the application page.')}
              >
                Approve resume & application
              </button>
            )}
            {(app.status === 'approved' || app.status === 'applying') && (
              <button className="btn btn-primary" disabled={busy === 'open'} onClick={() => void goToApplication()}>
                Go to application page ↗
              </button>
            )}
            {(app.status === 'approved' || app.status === 'applying') && (
              <button
                className="btn btn-secondary"
                disabled={busy === 'submitted'}
                onClick={() => {
                  if (window.confirm('Confirm that YOU submitted this application on the employer\'s site. The app cannot verify it.')) {
                    void act('submitted', () => markSubmitted(applicationId), 'Recorded as submitted (self-reported).')
                  }
                }}
              >
                I submitted it
              </button>
            )}
            {app.status !== 'submitted' && app.status !== 'withdrawn' && (
              <button className="btn btn-ghost" disabled={busy === 'withdraw'} onClick={() => window.confirm('Withdraw this application?') && void act('withdraw', () => withdrawApplication(applicationId))}>
                Withdraw
              </button>
            )}
          </div>
        )}
      </div>
    </div>
  )
}
