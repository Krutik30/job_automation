import { useCallback, useEffect, useState } from 'react'
import { APPLICATION_STATUS_LABEL, type ApplicationStatus } from '../api/applications'
import { duplicateVersion } from '../api/resume'
import {
  artifactText, downloadArtifact, ensureArtifact, getLibraryEntry, listLibrary, setLabel,
  type ArtifactFormat, type LibraryDetail, type LibraryEntry, type LibraryFilters,
} from '../api/resumeLibrary'
import { Badge, Busy, EmptyState, Notice } from '../components/ui/Feedback'
import HelpLink from '../help/HelpLink'
import { relative, when } from '../lib/format'
import { href } from '../lib/router'
import './ResumeLibrary.css'

const FORMAT_LABEL: Record<ArtifactFormat, string> = { pdf: 'PDF', docx: 'Word', html: 'HTML', txt: 'Text' }
const STATUS_LABEL: Record<LibraryEntry['status'], string> = { draft: 'Draft', approved: 'Approved', superseded: 'Earlier approved' }
const kb = (n: number) => (n < 1024 ? `${n} B` : `${Math.round(n / 1024)} KB`)
const entryName = (e: LibraryEntry) => e.label || `${e.job_title} — ${e.job_company} (v${e.version_number})`

/**
 * Resume Library: every generated resume version and its saved files.
 * Downloads return the stored bytes (checksum verified), never a new
 * rendering. Nothing here changes an existing version.
 */
export default function ResumeLibrary({ onOpenResumeStudio }: { onOpenResumeStudio: (jobId: string) => void }) {
  const [filters, setFilters] = useState<LibraryFilters>({})
  const [entries, setEntries] = useState<LibraryEntry[] | null>(null)
  const [error, setError] = useState('')
  const [selected, setSelected] = useState<string | null>(null)

  const load = useCallback(async () => {
    try {
      setEntries(await listLibrary(filters))
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load the resume library')
    }
  }, [filters])
  useEffect(() => {
    const t = window.setTimeout(() => void load(), 250)
    return () => window.clearTimeout(t)
  }, [load])

  const set = (patch: Partial<LibraryFilters>) => setFilters((f) => ({ ...f, ...patch }))
  const filtered = Object.values(filters).some((v) => v !== undefined && v !== '' && v !== false)

  return (
    <div className="page resume-library">
      <header className="page-head">
        <div>
          <h1>Resume Library</h1>
          <p className="muted">Every resume you generated, with the exact files that were saved. <HelpLink article="resume-library">How the Resume Store works</HelpLink></p>
        </div>
      </header>

      <section className="rl-filters" aria-label="Search and filters">
        <input type="search" placeholder="Company, job title or resume name" value={filters.q ?? ''} onChange={(e) => set({ q: e.target.value })} aria-label="Search" />
        <input placeholder="Company" value={filters.company ?? ''} onChange={(e) => set({ company: e.target.value })} aria-label="Company" />
        <input placeholder="Job title" value={filters.title ?? ''} onChange={(e) => set({ title: e.target.value })} aria-label="Job title" />
        <label>From <input type="date" value={filters.from ?? ''} onChange={(e) => set({ from: e.target.value })} /></label>
        <label>To <input type="date" value={filters.to ?? ''} onChange={(e) => set({ to: e.target.value })} /></label>
        <select value={filters.application_status ?? ''} onChange={(e) => set({ application_status: e.target.value })} aria-label="Application status">
          <option value="">Any application status</option>
          <option value="none">No application</option>
          {(Object.keys(APPLICATION_STATUS_LABEL) as ApplicationStatus[]).map((s) => <option key={s} value={s}>{APPLICATION_STATUS_LABEL[s]}</option>)}
        </select>
        <select value={filters.format ?? ''} onChange={(e) => set({ format: e.target.value as ArtifactFormat | '' })} aria-label="Saved format">
          <option value="">Any saved format</option>
          {(Object.keys(FORMAT_LABEL) as ArtifactFormat[]).map((f) => <option key={f} value={f}>{FORMAT_LABEL[f]} saved</option>)}
        </select>
        <label className="rl-check"><input type="checkbox" checked={!!filters.submitted} onChange={(e) => set({ submitted: e.target.checked })} /> Submitted only</label>
        {filtered && <button className="btn btn-ghost btn-sm" onClick={() => setFilters({})}>Clear filters</button>}
      </section>

      {error && <Notice kind="error" onRetry={() => void load()}>{error}</Notice>}
      <div className={`rl-layout ${selected ? 'has-detail' : ''}`}>
        <div className="rl-list">
          {!entries ? <Busy label="Loading resumes" /> : entries.length === 0 ? (
            filtered ? <EmptyState title="No resume matches these filters">Change or clear the filters.</EmptyState> : (
              <EmptyState title="No resumes yet" action={<a className="btn btn-primary" href={href('resume')}>Open Resume Studio</a>}>
                Generate a tailored resume for a job in Resume Studio. Every version you generate is kept here, even after the job or application changes.
              </EmptyState>
            )
          ) : (
            <ul>
              {entries.map((e) => (
                <li key={e.id}>
                  <button className={`rl-item ${selected === e.id ? 'is-selected' : ''}`} onClick={() => setSelected(e.id)} aria-pressed={selected === e.id}>
                    <strong>{entryName(e)}</strong>
                    <span className="muted small">{e.job_company} · {e.job_title} · v{e.version_number} · {relative(e.created_at)}</span>
                    <span className="rl-badges">
                      <Badge tone={e.status === 'approved' ? 'ok' : 'neutral'}>{STATUS_LABEL[e.status] ?? e.status}</Badge>
                      {e.submitted_with_this && <Badge tone="brand">Submitted with this version</Badge>}
                      {e.application_status && !e.submitted_with_this && <Badge>{APPLICATION_STATUS_LABEL[e.application_status as ApplicationStatus] ?? e.application_status}</Badge>}
                      {e.formats.map((f) => <Badge key={f}>{FORMAT_LABEL[f] ?? f}</Badge>)}
                      {!e.job_exists && <Badge tone="warn">Job removed</Badge>}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
        {selected && <Detail id={selected} onClose={() => setSelected(null)} onChanged={() => void load()} onSelect={setSelected} onOpenResumeStudio={onOpenResumeStudio} />}
      </div>
    </div>
  )
}

function Detail({ id, onClose, onChanged, onSelect, onOpenResumeStudio }: {
  id: string
  onClose: () => void
  onChanged: () => void
  onSelect: (id: string) => void
  onOpenResumeStudio: (jobId: string) => void
}) {
  const [d, setD] = useState<LibraryDetail | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState('')
  const [preview, setPreview] = useState<string | null>(null)
  const [compare, setCompare] = useState<{ id: string; html: string | null } | null>(null)
  const [label, setLabelText] = useState('')

  const load = useCallback(async () => {
    try {
      const detail = await getLibraryEntry(id)
      setD(detail)
      setLabelText(detail.entry.label ?? '')
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load this resume')
    }
  }, [id])
  useEffect(() => {
    setD(null)
    setPreview(null)
    setCompare(null)
    void load()
  }, [load])

  async function act(name: string, fn: () => Promise<unknown>) {
    setBusy(name)
    setError('')
    try {
      await fn()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Action failed')
    } finally {
      setBusy('')
    }
  }

  /** HTML of a version: the saved HTML artifact (saved now if missing). */
  async function htmlOf(versionId: string): Promise<string> {
    const a = await ensureArtifact(versionId, 'html')
    return artifactText(a.id)
  }

  if (error && !d) return <aside className="rl-detail"><Notice kind="error" onRetry={() => void load()}>{error}</Notice></aside>
  if (!d) return <aside className="rl-detail"><Busy label="Loading resume" /></aside>
  const e = d.entry
  return (
    <aside className="rl-detail" aria-label="Resume details">
      <div className="rl-detail-head">
        <h2>{entryName(e)}</h2>
        <button className="icon-btn" aria-label="Close details" onClick={onClose}>×</button>
      </div>
      {error && <Notice kind="error">{error}</Notice>}
      <dl className="info-list">
        <div><dt>Job</dt><dd>{e.job_title} — {e.job_company}{!e.job_exists && <span className="muted small"> (the job was removed; this resume is kept)</span>}</dd></div>
        <div><dt>Version</dt><dd>v{e.version_number} · {STATUS_LABEL[e.status] ?? e.status} · created {when(e.created_at)}{e.approved_at ? ` · approved ${when(e.approved_at)}` : ''}</dd></div>
        <div><dt>Blueprint</dt><dd>{e.blueprint_name ?? (e.blueprint_id ? 'Deleted blueprint' : 'None')}</dd></div>
        <div><dt>Career selection</dt><dd>{e.selection_id ? `Revision ${e.selection_revision ?? '—'} (snapshot stored with this version)` : 'Whole profile (generated before career selections)'}</dd></div>
        <div><dt>Application</dt><dd>
          {e.application_id ? <><a href={href('applications')}>{APPLICATION_STATUS_LABEL[e.application_status as ApplicationStatus] ?? e.application_status}</a>{e.submitted_with_this && <> · <strong>submitted with this exact version</strong></>}</> : 'None'}
        </dd></div>
      </dl>
      <label className="field rl-label">
        <span>Resume name</span>
        <span className="row">
          <input value={label} maxLength={120} onChange={(ev) => setLabelText(ev.target.value)} placeholder={`${e.job_title} — ${e.job_company}`} />
          <button className="btn btn-secondary btn-sm" disabled={busy === 'label' || label === (e.label ?? '')} onClick={() => void act('label', async () => { await setLabel(e.id, label); await load(); onChanged() })}>Save name</button>
        </span>
      </label>

      <h3>Files</h3>
      <p className="muted small">Downloads return the saved file exactly as stored. A format not saved yet is saved the first time you download it.</p>
      <div className="row">
        {(['pdf', 'docx', 'html'] as ArtifactFormat[]).map((f) => (
          <button key={f} className="btn btn-secondary btn-sm" disabled={!!busy} onClick={() => void act(f, async () => {
            // Returns the file already saved for this content, or saves it now.
            const a = await ensureArtifact(e.id, f)
            await downloadArtifact(a)
            await load()
            onChanged()
          })}>{busy === f ? 'Preparing…' : `Download ${FORMAT_LABEL[f]}`}</button>
        ))}
        <button className="btn btn-ghost btn-sm" disabled={!!busy} onClick={() => void act('preview', async () => setPreview(await htmlOf(e.id)))}>Preview</button>
      </div>
      {preview !== null && (
        <iframe className="rl-preview" title="Resume preview" sandbox="" srcDoc={preview} />
      )}

      {d.artifacts.length > 0 && (
        <details className="rl-artifacts">
          <summary>Saved files ({d.artifacts.length})</summary>
          <div className="table-scroll">
            <table className="ops-table">
              <thead><tr><th>Format</th><th>Saved</th><th>Size</th><th>Renderer</th><th>Checksum</th><th /></tr></thead>
              <tbody>{d.artifacts.map((a) => (
                <tr key={a.id}>
                  <td>{FORMAT_LABEL[a.format] ?? a.format}</td>
                  <td title={when(a.created_at)}>{relative(a.created_at)}{a.provenance.version_status ? ` (${a.provenance.version_status})` : ''}</td>
                  <td>{kb(a.byte_size)}</td>
                  <td>{a.template_id} v{a.template_version} · r{a.renderer_version}</td>
                  <td><code title={a.sha256}>{a.sha256.slice(0, 12)}</code></td>
                  <td><button className="btn btn-ghost btn-sm" onClick={() => void act(a.id, () => downloadArtifact(a))}>Download</button></td>
                </tr>
              ))}</tbody>
            </table>
          </div>
        </details>
      )}

      <h3>Version history</h3>
      {d.history.length === 0 ? <p className="muted small">No other versions for this job.</p> : (
        <ul className="rl-history">{d.history.map((h) => (
          <li key={h.id}>
            <button className="btn btn-link" onClick={() => onSelect(h.id)}>v{h.version_number} · {STATUS_LABEL[h.status] ?? h.status}</button>
            <span className="muted small"> {relative(h.created_at)}{h.submitted_with_this ? ' · submitted' : ''}</span>
            <button className="btn btn-ghost btn-sm" disabled={!!busy} onClick={() => void act(`cmp-${h.id}`, async () => {
              setCompare({ id: h.id, html: null })
              const [mine, theirs] = await Promise.all([preview ?? htmlOf(e.id), htmlOf(h.id)])
              setPreview(mine)
              setCompare({ id: h.id, html: theirs })
            })}>Compare</button>
          </li>
        ))}</ul>
      )}
      {compare && (
        <div className="rl-compare">
          <div><p className="small"><strong>This version</strong> (v{e.version_number})</p>{preview !== null && <iframe className="rl-preview" title="This version" sandbox="" srcDoc={preview} />}</div>
          <div><p className="small"><strong>v{d.history.find((h) => h.id === compare.id)?.version_number}</strong></p>{compare.html === null ? <Busy label="Loading" /> : <iframe className="rl-preview" title="Compared version" sandbox="" srcDoc={compare.html} />}</div>
        </div>
      )}

      <h3>New version</h3>
      <p className="muted small">Creates an editable copy for the same job. This version and its files stay exactly as they are.</p>
      <div className="row">
        <button className="btn btn-primary btn-sm" disabled={!!busy || !e.job_id} onClick={() => void act('dup', async () => {
          await duplicateVersion(e.id)
          if (e.job_id) onOpenResumeStudio(e.job_id)
        })}>Create a new version from this one</button>
        {e.job_id && <button className="btn btn-ghost btn-sm" onClick={() => onOpenResumeStudio(e.job_id!)}>Open the job in Resume Studio</button>}
      </div>
      {!e.job_id && <p className="muted small">The job was removed, so a new version cannot be generated for it. This resume and its files remain available.</p>}
    </aside>
  )
}
