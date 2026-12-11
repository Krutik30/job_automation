import { useState } from 'react'
import { prepareApplication } from '../api/applications'
import { deleteJob, patchJob, type Job, type JobStatus } from '../api/jobs'
import { useJobAnalysis } from '../lib/useJobAnalysis'
import JobWorkspace from './JobWorkspace'

interface Props {
  job: Job
  variant?: 'overlay' | 'panel'
  onClose: () => void
  /** Called with the updated job (status, notes, analysis finished). */
  onJobChanged: (job: Job) => void
  onDeleted: (id: string) => void
  onOpenResumeStudio?: (job: Job) => void
  /** Called when an analysis finishes (lists may refresh scores). */
  onAnalyzed?: () => void
}

/** Job Opportunity Workspace with analysis polling and triage actions,
 *  shared by Discover, Saved Jobs, Applications and Home. */
export default function JobDetail({ job, variant, onClose, onJobChanged, onDeleted, onOpenResumeStudio, onAnalyzed }: Props) {
  const [version, setVersion] = useState(0)
  const [error, setError] = useState('')
  const [preparing, setPreparing] = useState(false)

  /** Create/resume the application package, then open it for review. */
  async function prepare() {
    setPreparing(true)
    setError('')
    try {
      const app = await prepareApplication(job.id)
      window.location.hash = `/applications?app=${app.id}`
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not prepare the application')
    } finally {
      setPreparing(false)
    }
  }
  const { analysis, analyzing, label, error: analysisError, analyze } = useJobAnalysis(job.id, job.analysis_status, () => {
    setVersion((v) => v + 1)
    onAnalyzed?.()
  })

  async function changeStatus(next: JobStatus) {
    setError('')
    try {
      const updated = await patchJob(job.id, { status: next })
      onJobChanged({ ...job, ...updated, status: next })
      setVersion((v) => v + 1)
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Status update failed')
    }
  }

  async function remove() {
    if (!window.confirm(`Delete ${job.title} at ${job.company}? This cannot be undone.`)) return
    try {
      await deleteJob(job.id)
      onDeleted(job.id)
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Delete failed')
    }
  }

  const message = error || analysisError
  return (
    <>
      {message && <div className="toast toast-error" role="alert">{message}</div>}
      <JobWorkspace
        key={job.id}
        job={job}
        analysis={analysis}
        version={version}
        variant={variant}
        analyzing={analyzing}
        analyzeLabel={label}
        onAnalyze={() => void analyze()}
        onChangeStatus={(next) => void changeStatus(next)}
        onJobUpdated={(updated) => onJobChanged({ ...job, ...updated })}
        onOpenResumeStudio={onOpenResumeStudio ? () => onOpenResumeStudio(job) : undefined}
        onPrepareApplication={() => void prepare()}
        preparing={preparing}
        onDelete={() => void remove()}
        onClose={onClose}
      />
    </>
  )
}
