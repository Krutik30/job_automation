import { useState } from 'react'
import {
  TAG_CATEGORY_LABEL, approveVariant, createTag, createVariant, deleteVariant, draftVariant, linkEvidence, linkTag,
  rejectVariant, removeTrackItem, setTrackItem, unlinkEvidence, unlinkTag, updateVariant,
  type AssetType, type Contribution, type Library, type TagCategory, type Variant,
} from '../api/library'
import { Badge } from './ui/Feedback'

/** Organising controls shared by career records and contributions: tags,
 *  track membership (with relevance) and supporting evidence. All of them
 *  create references only; the record itself is never copied or changed. */

type Run = (label: string, fn: () => Promise<unknown>) => void

export function AssetChips({ lib, type, id }: { lib: Library; type: AssetType; id: string }) {
  const tags = lib.tag_links.filter((l) => l.asset_type === type && l.asset_id === id)
    .map((l) => lib.tags.find((t) => t.id === l.target_id)).filter((t) => t !== undefined)
  const tracks = lib.track_items.filter((l) => l.asset_type === type && l.asset_id === id)
    .map((l) => ({ link: l, track: lib.tracks.find((t) => t.id === l.target_id) })).filter((x) => x.track && !x.track.archived_at)
  const evidence = lib.evidence_links.filter((l) => l.asset_type === type && l.asset_id === id).length
  if (!tags.length && !tracks.length && !evidence) return null
  return <span className="lib-chips">
    {tracks.map(({ link, track }) => <Badge key={link.target_id} tone="brand" title={`Track (${link.relevance ?? 'primary'})`}>
      {track?.name}{link.relevance === 'secondary' ? ' · secondary' : ''}</Badge>)}
    {tags.map((t) => <Badge key={t.id} title={TAG_CATEGORY_LABEL[t.category]}>#{t.name}</Badge>)}
    {evidence > 0 && <Badge tone="ok" title="Linked evidence">{evidence} evidence</Badge>}
  </span>
}

export function AssetTools({ lib, type, id, run }: { lib: Library; type: AssetType; id: string; run: Run }) {
  const [category, setCategory] = useState<TagCategory>('technical_skill')
  const [name, setName] = useState('')
  const linkedTags = new Set(lib.tag_links.filter((l) => l.asset_type === type && l.asset_id === id).map((l) => l.target_id))
  const items = lib.track_items.filter((l) => l.asset_type === type && l.asset_id === id)
  const linkedEvidence = new Set(lib.evidence_links.filter((l) => l.asset_type === type && l.asset_id === id).map((l) => l.target_id))
  const evidence = lib.assets.filter((a) => a.asset_type === 'evidence')

  const addTag = () => {
    const n = name.trim()
    if (!n) return
    run('Adding tag', async () => { const tag = await createTag({ category, name: n }); await linkTag(tag.id, type, id); setName('') })
  }

  return <div className="lib-tools">
    <div>
      <p className="lib-tools-title">Tags <span className="muted">(labels for finding and filtering — not proof of skill)</span></p>
      <div className="lib-chips">
        {lib.tags.filter((t) => linkedTags.has(t.id)).map((t) => <button key={t.id} type="button" className="lib-chip"
          aria-label={`Remove tag ${t.name}`} onClick={() => run('Removing tag', () => unlinkTag(t.id, type, id))}>#{t.name} ×</button>)}
      </div>
      <div className="lib-row">
        <select aria-label="Existing tag" value="" onChange={(e) => e.target.value && run('Adding tag', () => linkTag(e.target.value, type, id))}>
          <option value="">Add an existing tag…</option>
          {lib.tag_categories.map((c) => {
            const options = lib.tags.filter((t) => t.category === c && !linkedTags.has(t.id))
            return options.length ? <optgroup key={c} label={TAG_CATEGORY_LABEL[c]}>{options.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}</optgroup> : null
          })}
        </select>
        <select aria-label="New tag category" value={category} onChange={(e) => setCategory(e.target.value as TagCategory)}>
          {lib.tag_categories.map((c) => <option key={c} value={c}>{TAG_CATEGORY_LABEL[c]}</option>)}
        </select>
        <input aria-label="New tag name" placeholder="New tag" value={name} maxLength={80} onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); addTag() } }} />
        <button type="button" className="btn btn-secondary btn-sm" disabled={!name.trim()} onClick={addTag}>Add</button>
      </div>
    </div>
    {type !== 'track' && <div>
      <p className="lib-tools-title">Career tracks</p>
      {lib.tracks.filter((t) => !t.archived_at).length === 0 && <p className="muted small">Create a track above to organise records by job category.</p>}
      <div className="lib-row">
        {lib.tracks.filter((t) => !t.archived_at).map((t) => {
          const item = items.find((i) => i.target_id === t.id)
          return <span key={t.id} className="lib-track-toggle">
            <label><input type="checkbox" checked={!!item}
              onChange={(e) => run('Updating track', () => e.target.checked ? setTrackItem(t.id, type, id) : removeTrackItem(t.id, type, id))} /> {t.name}</label>
            {item && <select aria-label={`Relevance for ${t.name}`} value={item.relevance ?? 'primary'}
              onChange={(e) => run('Updating track', () => setTrackItem(t.id, type, id, e.target.value as 'primary' | 'secondary'))}>
              <option value="primary">primary</option><option value="secondary">secondary</option>
            </select>}
          </span>
        })}
      </div>
    </div>}
    {type !== 'evidence' && type !== 'track' && <div>
      <p className="lib-tools-title">Supporting evidence</p>
      <ul className="lib-evidence">
        {evidence.filter((e) => linkedEvidence.has(e.id)).map((e) => <li key={e.id}>{e.title} <span className="muted">({e.subtitle})</span>
          <button type="button" className="btn-link" onClick={() => run('Unlinking evidence', () => unlinkEvidence(e.id, type, id))}>Unlink</button></li>)}
      </ul>
      {evidence.length === 0
        ? <p className="muted small">No evidence yet. Add links, documents or notes under Evidence in the career records below.</p>
        : <select aria-label="Link evidence" value="" onChange={(e) => e.target.value && run('Linking evidence', () => linkEvidence(e.target.value, type, id))}>
          <option value="">Link evidence…</option>
          {evidence.filter((e) => !linkedEvidence.has(e.id)).map((e) => <option key={e.id} value={e.id}>{e.title}</option>)}
        </select>}
    </div>}
  </div>
}

/** Approved alternative wordings of one contribution. The original fact is
 *  shown separately and never edited from here. */
export function VariantsPanel({ lib, contribution, run }: { lib: Library; contribution: Contribution; run: Run }) {
  const variants = lib.variants.filter((v) => v.contribution_id === contribution.id)
  const [angle, setAngle] = useState('')
  const [text, setText] = useState('')
  const [editing, setEditing] = useState<string | null>(null)
  const [draft, setDraft] = useState('')

  const statusBadge = (v: Variant) => v.status === 'approved' ? <Badge tone="ok">Approved</Badge>
    : v.status === 'rejected' ? <Badge>Rejected</Badge> : <Badge tone="warn">Draft — needs your approval</Badge>

  return <div className="lib-variants">
    <p className="lib-tools-title">Presentation variants <span className="muted">(other wordings of the same work for different job types)</span></p>
    <p className="lib-original"><Badge tone="brand">Original fact</Badge> {contribution.text}</p>
    {variants.map((v) => <div key={v.id} className={`lib-variant lib-variant-${v.status}`}>
      <div className="lib-row">
        <strong>{v.angle}</strong>
        {v.origin === 'ai' ? <Badge tone="warn" title={v.model ?? undefined}>AI-generated wording</Badge> : <Badge>Your wording</Badge>}
        {statusBadge(v)}
        {v.track_id && <Badge tone="brand">{lib.tracks.find((t) => t.id === v.track_id)?.name}</Badge>}
      </div>
      {editing === v.id
        ? <div className="lib-row"><textarea rows={2} value={draft} onChange={(e) => setDraft(e.target.value)} aria-label="Variant wording" />
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => run('Saving wording', async () => { await updateVariant(v.id, { text: draft }); setEditing(null) })}>Save</button>
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => setEditing(null)}>Cancel</button></div>
        : <p>{v.text}</p>}
      {v.review_notes.length > 0 && <ul className="lib-notes">{v.review_notes.map((n) => <li key={n}>{n}</li>)}</ul>}
      <div className="lib-row">
        {v.status !== 'approved' && <button type="button" className="btn-link" onClick={() => run('Approving', () => approveVariant(v.id))}>Approve</button>}
        {v.status !== 'rejected' && <button type="button" className="btn-link" onClick={() => run('Rejecting', () => rejectVariant(v.id))}>Reject</button>}
        <button type="button" className="btn-link" onClick={() => { setEditing(v.id); setDraft(v.text) }}>Edit</button>
        <button type="button" className="btn-link" onClick={() => window.confirm('Delete this wording?') && run('Deleting', () => deleteVariant(v.id))}>Delete</button>
      </div>
    </div>)}
    <div className="lib-row">
      <input aria-label="Angle" placeholder="Angle, e.g. Data engineering" value={angle} maxLength={80} onChange={(e) => setAngle(e.target.value)} />
      <button type="button" className="btn btn-secondary btn-sm" disabled={!angle.trim()}
        onClick={() => run('Drafting with AI', async () => { await draftVariant(contribution.id, { angle: angle.trim() }) })}>Draft with AI</button>
    </div>
    <div className="lib-row">
      <textarea rows={2} placeholder="Or write the wording yourself" value={text} onChange={(e) => setText(e.target.value)} aria-label="New wording" />
      <button type="button" className="btn btn-secondary btn-sm" disabled={!angle.trim() || !text.trim()}
        onClick={() => run('Saving wording', async () => { await createVariant(contribution.id, { angle: angle.trim(), text: text.trim() }); setText('') })}>Save as draft</button>
    </div>
  </div>
}
