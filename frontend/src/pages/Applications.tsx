import { useCallback, useEffect, useMemo, useState } from 'react'
import { APPLICATION_STATUS_LABEL, listApplications, type Application, type ApplicationStatus } from '../api/applications'
import ApplicationReview from '../components/ApplicationReview'
import { relative } from '../lib/format'
import { href } from '../lib/router'
import HelpLink from '../help/HelpLink'

const COLUMNS: Array<{ title: string; statuses: ApplicationStatus[]; hint: string }> = [
  { title: 'Preparing', statuses: ['preparing'], hint: 'Analysis and tailored resume in progress' },
  { title: 'Review', statuses: ['ready_for_review'], hint: 'Ready for your one-step review' },
  { title: 'Ready to apply', statuses: ['approved', 'applying'], hint: 'Approved — apply on the employer site' },
  { title: 'Submitted', statuses: ['submitted'], hint: 'Confirmed by you' },
]

/** Open a specific application from a link like `#/applications?app=<id>`. */
function requestedApp(): string | null {
  const query = window.location.hash.split('?')[1] ?? ''
  return new URLSearchParams(query).get('app')
}

/** Application pipeline (Milestone 4): one application per job, prepared
 *  automatically when you mark a job Interested or click Prepare application. */
export default function Applications({ onOpenResumeStudio }: { onOpenResumeStudio: (jobId: string) => void }) {
  const [apps, setApps] = useState<Application[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [open, setOpen] = useState<string | null>(requestedApp)
  const [showWithdrawn, setShowWithdrawn] = useState(false)

  const load = useCallback(async () => {
    try {
      setApps(await listApplications())
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load applications')
    } finally {
      setLoading(false)
    }
  }, [])
  useEffect(() => {
    void load()
  }, [load])
  // Keep "Preparing" cards current without manual refresh.
  const preparing = apps.some((a) => a.status === 'preparing')
  useEffect(() => {
    if (!preparing) return
    const t = setTimeout(() => void load(), 8000)
    return () => clearTimeout(t)
  }, [preparing, apps, load])

  const withdrawn = useMemo(() => apps.filter((a) => a.status === 'withdrawn'), [apps])

  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>Applications</h1>
          <p className="muted">Mark a job Interested (☆) or click “Prepare application” — the analysis, tailored resume and cover letter are prepared for your review. Nothing is ever submitted for you. <HelpLink article="application-approval">How applications work</HelpLink></p>
        </div>
      </header>
      {error && <div className="alert alert-error" role="alert"><p>{error}</p><button className="btn btn-ghost" onClick={() => void load()}>Try again</button></div>}
      {!loading && apps.length === 0 ? (
        <div className="empty">
          <h3>No applications yet</h3>
          <p>Open a job in Discover and choose “Prepare application”, or mark it Interested.</p>
          <a className="btn btn-primary" href={href('discover')}>Go to Discover</a>
        </div>
      ) : (
        <div className="pipeline pipeline-4" aria-busy={loading}>
          {COLUMNS.map((col) => {
            const items = apps.filter((a) => col.statuses.includes(a.status))
            return (
              <section key={col.title} className="pipeline-col" aria-label={col.title}>
                <header>
                  <h2>{col.title}</h2>
                  <span className="count">{items.length}</span>
                </header>
                <p className="muted small">{col.hint}</p>
                {items.map((a) => (
                  <article key={a.id} className="pipe-card">
                    <button className="pipe-main" onClick={() => setOpen(a.id)}>
                      <strong>{a.job_title}</strong>
                      <span>{a.job_company}</span>
                      <small className={a.prepare_error ? 'pipe-error' : 'muted'}>
                        {a.prepare_error ?? `${APPLICATION_STATUS_LABEL[a.status]} · ${relative(a.updated_at)}`}
                      </small>
                    </button>
                  </article>
                ))}
                {!loading && items.length === 0 && <p className="pipe-empty">Nothing here.</p>}
              </section>
            )
          })}
        </div>
      )}
      {withdrawn.length > 0 && (
        <p className="small">
          <button className="btn-link" onClick={() => setShowWithdrawn((v) => !v)}>{showWithdrawn ? 'Hide' : 'Show'} {withdrawn.length} withdrawn</button>
        </p>
      )}
      {showWithdrawn && (
        <ul className="withdrawn-list">
          {withdrawn.map((a) => <li key={a.id}><button className="btn-link" onClick={() => setOpen(a.id)}>{a.job_title} · {a.job_company}</button></li>)}
        </ul>
      )}
      <p className="muted small">Contacts and follow-up reminders are not tracked yet; use notes in each job's workspace. All activity is recorded in the job's timeline.</p>
      {open && (
        <ApplicationReview
          applicationId={open}
          onClose={() => {
            setOpen(null)
            if (requestedApp()) window.history.replaceState(null, '', href('applications'))
          }}
          onChanged={() => void load()}
          onOpenResumeStudio={onOpenResumeStudio}
        />
      )}
    </div>
  )
}
