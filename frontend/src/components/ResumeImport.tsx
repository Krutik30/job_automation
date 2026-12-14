import { useCallback, useEffect, useMemo, useState, type ChangeEvent } from 'react'
import {
  applyImport, createImport, deleteImport, deleteImportFile, downloadImportFile, extractImport, fileToBase64, getImport, listImports,
  type ImportSummary, type ImportView, type Proposal, type ProposalKind,
} from '../api/resume'
import { errorMessage } from '../lib/errors'
import { Badge, Busy, Notice } from './ui/Feedback'
import './ResumeImport.css'

/** Resume import / career profile onboarding: upload → extract (AI or
 *  basic rules) → review each record (approve, edit, reject, replace a
 *  duplicate) → save only approved records to the Master Career Profile.
 *  Used by Career Profile (onboarding) and Resume Studio. */

type Field = { key: string; label: string; type: 'text' | 'textarea' | 'date' | 'list' | 'bool' }
const FIELDS: Record<ProposalKind, Field[]> = {
  profile: [
    { key: 'full_name', label: 'Full name', type: 'text' }, { key: 'headline', label: 'Headline', type: 'text' },
    { key: 'professional_summary', label: 'Summary', type: 'textarea' }, { key: 'email', label: 'Email', type: 'text' },
    { key: 'phone', label: 'Phone', type: 'text' }, { key: 'location', label: 'Location', type: 'text' },
    { key: 'linkedin_url', label: 'LinkedIn', type: 'text' }, { key: 'github_url', label: 'GitHub', type: 'text' },
    { key: 'portfolio_url', label: 'Portfolio', type: 'text' },
  ],
  experience: [
    { key: 'job_title', label: 'Job title', type: 'text' }, { key: 'company_name', label: 'Employer', type: 'text' },
    { key: 'location', label: 'Location', type: 'text' }, { key: 'employment_type', label: 'Employment type', type: 'text' },
    { key: 'start_date', label: 'Start (YYYY-MM)', type: 'date' }, { key: 'end_date', label: 'End (YYYY-MM)', type: 'date' },
    { key: 'is_current', label: 'Current job', type: 'bool' }, { key: 'description', label: 'Responsibilities', type: 'textarea' },
    { key: 'achievements', label: 'Achievements (one per line)', type: 'list' },
  ],
  project: [
    { key: 'name', label: 'Name', type: 'text' }, { key: 'role', label: 'Role', type: 'text' },
    { key: 'description', label: 'Description', type: 'textarea' }, { key: 'technologies', label: 'Technologies (one per line)', type: 'list' },
    { key: 'outcomes', label: 'Outcomes', type: 'textarea' }, { key: 'project_url', label: 'Link', type: 'text' },
  ],
  skill: [{ key: 'name', label: 'Skill', type: 'text' }, { key: 'category', label: 'Category', type: 'text' }],
  education: [
    { key: 'institution', label: 'Institution', type: 'text' }, { key: 'degree', label: 'Degree', type: 'text' },
    { key: 'field_of_study', label: 'Field of study', type: 'text' }, { key: 'grade', label: 'Grade', type: 'text' },
    { key: 'start_date', label: 'Start (YYYY-MM)', type: 'date' }, { key: 'end_date', label: 'End (YYYY-MM)', type: 'date' },
  ],
  certification: [
    { key: 'name', label: 'Name', type: 'text' }, { key: 'issuing_organization', label: 'Issued by', type: 'text' },
    { key: 'issue_date', label: 'Issued (YYYY-MM)', type: 'date' },
  ],
}
const GROUPS: Array<{ kind: ProposalKind; title: string }> = [
  { kind: 'profile', title: 'Personal details and summary' }, { kind: 'experience', title: 'Employment history' },
  { kind: 'project', title: 'Projects' }, { kind: 'skill', title: 'Skills' }, { kind: 'education', title: 'Education' },
  { kind: 'certification', title: 'Certifications' },
]
const MAX_BYTES = 8 * 1024 * 1024

type Decision = 'approve' | 'reject' | 'undecided'
const statusOf = (p: Proposal) => p.status ?? 'pending'

function display(value: unknown, type: Field['type']): string {
  if (value == null || value === '') return ''
  if (type === 'list') return Array.isArray(value) ? value.join('\n') : String(value)
  if (type === 'date') return String(value).slice(0, 7)
  if (type === 'bool') return value ? 'Yes' : ''
  return String(value)
}

export default function ResumeImport({ onApplied }: { onApplied?: () => void }) {
  const [imports, setImports] = useState<ImportSummary[]>([])
  const [current, setCurrent] = useState<ImportView | null>(null)
  const [decisions, setDecisions] = useState<Record<string, Decision>>({})
  const [replace, setReplace] = useState<string[]>([])
  const [confirmReplace, setConfirmReplace] = useState(false)
  const [edits, setEdits] = useState<Record<string, Record<string, unknown>>>({})
  const [editing, setEditing] = useState<string | null>(null)
  const [text, setText] = useState('')
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')

  const refresh = useCallback(() => listImports().then(setImports).catch(() => undefined), [])
  useEffect(() => { void refresh() }, [refresh])

  async function act(label: string, fn: () => Promise<void>) {
    setBusy(label); setError(''); setNotice('')
    try { await fn() } catch (e) { setError(errorMessage(e, `${label} failed`)) } finally { setBusy('') }
  }

  /** Open an import: confident, new records start approved; anything
   *  uncertain or already in the profile waits for the user's decision. */
  const open = (v: ImportView) => {
    setCurrent(v)
    setEdits({}); setReplace([]); setConfirmReplace(false); setEditing(null)
    setDecisions(Object.fromEntries(v.proposals.filter(p => statusOf(p) === 'pending')
      .map((p): [string, Decision] => [p.key, !p.duplicate_of && !p.uncertain ? 'approve' : 'undecided'])))
  }

  const upload = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0]
    e.target.value = ''
    if (!file) return
    if (file.size > MAX_BYTES) { setError('The file is larger than 8 MB.'); return }
    void act('Uploading and reading the file', async () => {
      const data_base64 = await fileToBase64(file)
      open(await createImport({ file_name: file.name, content_type: file.type, data_base64 }))
      await refresh()
    })
  }

  const pending = useMemo(() => current?.proposals.filter(p => statusOf(p) === 'pending') ?? [], [current])
  const approved = pending.filter(p => decisions[p.key] === 'approve')
  const rejected = pending.filter(p => decisions[p.key] === 'reject')
  const replacing = approved.filter(p => replace.includes(p.key))

  const save = () => {
    if (!current) return
    if (replacing.length && !confirmReplace) { setError('Tick the confirmation to replace existing records, or untick "Replace".'); return }
    void act('Saving to your profile', async () => {
      const r = await applyImport(current.id, {
        keys: approved.map(p => p.key),
        edits: Object.fromEntries(Object.entries(edits).filter(([k]) => approved.some(p => p.key === k))),
        replace: replacing.map(p => p.key), confirm_replace: confirmReplace,
        reject: rejected.map(p => p.key),
      })
      open(r.import)
      const created = r.inserted.filter(i => i.action === 'created').length
      const updated = r.inserted.length - created
      setNotice([`${created} record(s) added`, updated ? `${updated} updated` : '', rejected.length ? `${rejected.length} rejected` : '']
        .filter(Boolean).join(', ') + '.' + (r.skipped.length ? ` Not saved: ${r.skipped.join(' ')}` : ''))
      onApplied?.()
      await refresh()
    })
  }

  const setField = (p: Proposal, field: Field, raw: string | boolean) => {
    const value = field.type === 'list' ? String(raw).split('\n').map(s => s.trim()).filter(Boolean) : raw
    setEdits(e => ({ ...e, [p.key]: { ...e[p.key], [field.key]: value } }))
    setDecisions(d => ({ ...d, [p.key]: 'approve' }))
  }
  const valueOf = (p: Proposal, key: string) => (edits[p.key] && key in edits[p.key] ? edits[p.key][key] : p.data[key])

  return <div className="ri">
    <p className="muted ri-intro">
      Upload your existing resume (PDF, Word .docx or text, up to 8 MB) or paste its text. Records are proposed for your review;
      nothing is added to your profile until you approve it, and existing records change only if you choose <em>Replace</em>.
      The original file and text are kept so you can always check where a record came from.
    </p>
    {busy && <Busy label={busy} />}
    {error && <Notice kind="error">{error}</Notice>}
    {notice && <Notice kind="success">{notice}</Notice>}

    <div className="ri-inputs">
      <label className="btn btn-primary">Upload resume
        <input type="file" hidden accept=".pdf,.docx,.txt,application/pdf,text/plain,application/vnd.openxmlformats-officedocument.wordprocessingml.document" onChange={upload} />
      </label>
      <details className="ri-paste"><summary>Paste text instead</summary>
        <textarea rows={6} value={text} onChange={e => setText(e.target.value)} placeholder="Paste your resume text…" aria-label="Resume text" />
        <button type="button" className="btn btn-secondary btn-sm" disabled={text.trim().length < 50 || !!busy}
          onClick={() => void act('Importing', async () => { open(await createImport({ text })); setText(''); await refresh() })}>Import pasted text</button>
      </details>
    </div>

    {imports.length > 0 && <div className="ri-history">
      <h4>Your imported resumes</h4>
      <ul>{imports.map(i => <li key={i.id}>
        <button type="button" className="btn-link" aria-current={current?.id === i.id}
          onClick={() => void act('Loading', async () => open(await getImport(i.id)))}>{i.file_name ?? 'Pasted text'}</button>
        <span className="muted"> {new Date(i.created_at).toLocaleDateString()} · {i.extraction_status === 'completed' ? `extracted (${i.extraction_method === 'basic' ? 'basic rules' : 'AI'})` : i.extraction_status.replace('_', ' ')}</span>
      </li>)}</ul>
    </div>}

    {current && <section className="ri-current" aria-label="Imported resume">
      <div className="ri-current-head">
        <h3>{current.file_name ?? 'Pasted text'}</h3>
        <div className="ri-actions">
          {current.has_file && <button type="button" className="btn btn-ghost btn-sm" onClick={() => void act('Downloading', () => downloadImportFile(current.id))}>Download original</button>}
          {current.has_file && <button type="button" className="btn btn-ghost btn-sm" onClick={() => {
            if (window.confirm('Delete the original file? The extracted text and your saved records stay.')) void act('Deleting the file', async () => open(await deleteImportFile(current.id)))
          }}>Delete original file</button>}
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => {
            if (window.confirm('Delete this import (file, text and review)? Records already saved to your profile stay.')) {
              void act('Deleting the import', async () => { await deleteImport(current.id); setCurrent(null); await refresh() })
            }
          }}>Delete import</button>
        </div>
      </div>
      {current.file_deleted_at && <p className="muted">Original file deleted on {new Date(current.file_deleted_at).toLocaleDateString()}; the text is kept.</p>}
      <details><summary>Original text (read-only)</summary><pre className="ri-source">{current.original_text}</pre></details>

      <div className="ri-extract">
        {current.ai_configured && <button type="button" className="btn btn-primary btn-sm" disabled={!!busy}
          onClick={() => void act('Extracting with AI — a local model can take a few minutes', async () => open(await extractImport(current.id, 'auto')))}>
          {current.proposals.length ? 'Extract again with AI' : 'Extract with AI'}</button>}
        <button type="button" className="btn btn-secondary btn-sm" disabled={!!busy}
          onClick={() => void act('Extracting with basic rules', async () => open(await extractImport(current.id, 'basic')))}>Basic extraction (no AI)</button>
        <span className="muted ri-privacy">AI extraction uses the provider configured for resume import. Online AI is used only if you allowed it in Account → AI and privacy.</span>
      </div>
      {current.extraction_error && <Notice kind={current.extraction_status === 'failed' ? 'error' : 'warning'}>{current.extraction_error}</Notice>}
      {current.extraction_status === 'completed' && <p className="muted">
        Extracted with {current.extraction_method === 'basic' ? 'basic text rules' : `AI${current.model ? ` (${current.model})` : ''}`}.
        Records marked <Badge tone="warn">Check this</Badge> could not be matched word-for-word with your resume.</p>}

      {GROUPS.map(g => {
        const items = current.proposals.filter(p => p.kind === g.kind)
        if (!items.length) return null
        return <fieldset key={g.kind} className="ri-group"><legend>{g.title} <span className="muted">({items.length})</span></legend>
          {items.map(p => {
            const status = statusOf(p)
            const decision = decisions[p.key] ?? 'undecided'
            const done = status !== 'pending'
            return <article key={p.key} className={`ri-card ri-${done ? status : decision}`}>
              <header>
                {!done && <input type="checkbox" aria-label={`Approve ${p.label}`} checked={decision === 'approve'}
                  onChange={e => setDecisions(d => ({ ...d, [p.key]: e.target.checked ? 'approve' : 'undecided' }))} />}
                <strong>{p.label}</strong>
                {status === 'added' && <Badge tone="ok">Added</Badge>}
                {status === 'updated' && <Badge tone="ok">Updated</Badge>}
                {status === 'rejected' && <Badge>Rejected</Badge>}
                {!done && p.duplicate_of && <Badge tone="brand" title="A record with the same identity is already in your profile">Already in your profile</Badge>}
                {!done && p.uncertain && <Badge tone="warn">Check this</Badge>}
                {edits[p.key] && <Badge>Edited</Badge>}
              </header>
              {editing === p.key
                ? <div className="ri-editor">{FIELDS[p.kind].map(f => <label key={f.key}><span>{f.label}</span>
                    {f.type === 'bool'
                      ? <input type="checkbox" checked={Boolean(valueOf(p, f.key))} onChange={e => setField(p, f, e.target.checked)} />
                      : f.type === 'textarea' || f.type === 'list'
                        ? <textarea rows={f.type === 'list' ? 4 : 3} value={display(valueOf(p, f.key), f.type)} onChange={e => setField(p, f, e.target.value)} />
                        : <input value={display(valueOf(p, f.key), f.type)} onChange={e => setField(p, f, e.target.value)} />}
                  </label>)}
                  <button type="button" className="btn btn-secondary btn-sm" onClick={() => setEditing(null)}>Done editing</button></div>
                : <dl className="ri-fields">{FIELDS[p.kind].map(f => {
                    const v = display(valueOf(p, f.key), f.type)
                    return v ? <div key={f.key}><dt>{f.label}</dt><dd>{f.type === 'list' ? <ul>{v.split('\n').map(x => <li key={x}>{x}</li>)}</ul> : v}</dd></div> : null
                  })}</dl>}
              {!done && p.notes && p.notes.length > 0 && <ul className="ri-notes">{p.notes.map(n => <li key={n}>{n}</li>)}</ul>}
              {p.source_excerpt && <details><summary>Where this came from in your resume</summary><pre className="ri-source">{p.source_excerpt}</pre></details>}
              {!done && <div className="ri-card-actions">
                {editing !== p.key && <button type="button" className="btn-link" onClick={() => setEditing(p.key)}>Edit</button>}
                {decision !== 'reject'
                  ? <button type="button" className="btn-link" onClick={() => setDecisions(d => ({ ...d, [p.key]: 'reject' }))}>Reject</button>
                  : <button type="button" className="btn-link" onClick={() => setDecisions(d => ({ ...d, [p.key]: 'undecided' }))}>Undo reject</button>}
                {p.duplicate_of && <label className="ri-replace"><input type="checkbox" checked={replace.includes(p.key)}
                  onChange={e => { setReplace(r => e.target.checked ? [...r, p.key] : r.filter(k => k !== p.key)); if (e.target.checked) setDecisions(d => ({ ...d, [p.key]: 'approve' })) }} />
                  {p.kind === 'profile' ? 'Replace existing details (otherwise only empty fields are filled)' : 'Replace the existing record'}</label>}
              </div>}
            </article>
          })}
        </fieldset>
      })}

      {pending.length > 0 && <div className="ri-save">
        {replacing.length > 0 && <label className="ri-confirm"><input type="checkbox" checked={confirmReplace} onChange={e => setConfirmReplace(e.target.checked)} />
          I confirm that {replacing.length} existing record(s) will be overwritten with the reviewed values.</label>}
        <button type="button" className="btn btn-primary" disabled={!!busy || (!approved.length && !rejected.length)} onClick={save}>
          Save {approved.length} approved{rejected.length ? `, reject ${rejected.length}` : ''}</button>
        <span className="muted">{pending.length - approved.length - rejected.length} still undecided — they stay here for later.</span>
      </div>}
    </section>}
  </div>
}
