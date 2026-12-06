import { useCallback, useEffect, useState, type FormEvent } from 'react'
import {
  createCareerRecord,
  deleteCareerRecord,
  getCareerRecords,
  updateCareerRecord,
  type CareerRecord,
  type CareerResource,
} from '../api/career'
import './CareerData.css'

type Field = {
  name: string
  label: string
  type?: string
  options?: string[]
  fullWidth?: boolean
}

type Section = {
  resource: CareerResource
  title: string
  description: string
  fields: Field[]
}

const sections: Section[] = [
  {
    resource: 'experiences',
    title: 'Work experience',
    description: 'Your employment history, responsibilities and achievements.',
    fields: [
      { name: 'company_name', label: 'Company', type: 'text' },
      { name: 'job_title', label: 'Job title', type: 'text' },
      { name: 'employment_type', label: 'Employment type', type: 'text' },
      { name: 'location', label: 'Location', type: 'text' },
      { name: 'start_date', label: 'Start date', type: 'date' },
      { name: 'end_date', label: 'End date', type: 'date' },
      { name: 'is_current', label: 'Currently working here', type: 'checkbox' },
      { name: 'description', label: 'Description', type: 'textarea', fullWidth: true },
      { name: 'achievements', label: 'Achievements (one per line)', type: 'textarea', fullWidth: true },
    ],
  },
  {
    resource: 'projects',
    title: 'Projects',
    description: 'Projects, technologies used and measurable outcomes.',
    fields: [
      { name: 'name', label: 'Project name', type: 'text' },
      { name: 'role', label: 'Your role', type: 'text' },
      { name: 'start_date', label: 'Start date', type: 'date' },
      { name: 'end_date', label: 'End date', type: 'date' },
      { name: 'project_url', label: 'Project URL', type: 'url' },
      { name: 'repository_url', label: 'Repository URL', type: 'url' },
      { name: 'technologies', label: 'Technologies (comma separated)', type: 'text', fullWidth: true },
      { name: 'description', label: 'Description', type: 'textarea', fullWidth: true },
      { name: 'outcomes', label: 'Outcomes', type: 'textarea', fullWidth: true },
    ],
  },
  {
    resource: 'skills',
    title: 'Skills',
    description: 'Technical and professional skills with proficiency levels.',
    fields: [
      { name: 'name', label: 'Skill name', type: 'text' },
      { name: 'category', label: 'Category', type: 'text' },
      {
        name: 'proficiency',
        label: 'Proficiency',
        type: 'select',
        options: ['beginner', 'intermediate', 'advanced', 'expert'],
      },
      { name: 'years_experience', label: 'Years of experience', type: 'number' },
    ],
  },
  {
    resource: 'education',
    title: 'Education',
    description: 'Your academic qualifications and education history.',
    fields: [
      { name: 'institution', label: 'Institution', type: 'text' },
      { name: 'degree', label: 'Degree', type: 'text' },
      { name: 'field_of_study', label: 'Field of study', type: 'text' },
      { name: 'location', label: 'Location', type: 'text' },
      { name: 'start_date', label: 'Start date', type: 'date' },
      { name: 'end_date', label: 'End date', type: 'date' },
      { name: 'grade', label: 'Grade / GPA', type: 'text' },
      { name: 'description', label: 'Description', type: 'textarea', fullWidth: true },
    ],
  },
  {
    resource: 'certifications',
    title: 'Certifications',
    description: 'Professional certifications and credentials.',
    fields: [
      { name: 'name', label: 'Certification name', type: 'text' },
      { name: 'issuing_organization', label: 'Issuing organization', type: 'text' },
      { name: 'issue_date', label: 'Issue date', type: 'date' },
      { name: 'expiry_date', label: 'Expiry date', type: 'date' },
      { name: 'credential_id', label: 'Credential ID', type: 'text' },
      { name: 'credential_url', label: 'Credential URL', type: 'url', fullWidth: true },
    ],
  },
  {
    resource: 'evidence',
    title: 'Career evidence',
    description: 'Keep links, notes and documents that support your career claims.',
    fields: [
      { name: 'title', label: 'Evidence title', type: 'text' },
      {
        name: 'evidence_type',
        label: 'Evidence type',
        type: 'select',
        options: ['document', 'link', 'note'],
      },
      { name: 'source_url', label: 'Source URL', type: 'url', fullWidth: true },
      { name: 'recorded_at', label: 'Date recorded', type: 'datetime-local' },
      { name: 'description', label: 'Description / notes', type: 'textarea', fullWidth: true },
      { name: 'storage_key', label: 'Storage reference', type: 'text', fullWidth: true },
    ],
  },
]

function emptyForm(section: Section): Record<string, string | boolean> {
  return Object.fromEntries(
    section.fields.map((field) => [
      field.name,
      field.type === 'checkbox' ? false : '',
    ]),
  )
}

function recordToForm(
  section: Section,
  record: CareerRecord,
): Record<string, string | boolean> {
  const result = emptyForm(section)

  for (const field of section.fields) {
    const value = record[field.name]

    if (field.type === 'checkbox') {
      result[field.name] = Boolean(value)
    } else if (field.type === 'datetime-local' && typeof value === 'string') {
      result[field.name] = value.slice(0, 16)
    } else if (field.name === 'achievements' && Array.isArray(value)) {
      result[field.name] = value.join('\n')
    } else if (field.name === 'technologies' && Array.isArray(value)) {
      result[field.name] = value.join(', ')
    } else {
      result[field.name] = value == null ? '' : String(value)
    }
  }

  return result
}

function formToPayload(
  section: Section,
  form: Record<string, string | boolean>,
): Record<string, unknown> {
  const payload: Record<string, unknown> = {}

  for (const field of section.fields) {
    const value = form[field.name]

    if (field.type === 'checkbox') {
      payload[field.name] = Boolean(value)
    } else if (field.name === 'achievements') {
      payload[field.name] = String(value)
        .split('\n')
        .map((item) => item.trim())
        .filter(Boolean)
    } else if (field.name === 'technologies') {
      payload[field.name] = String(value)
        .split(',')
        .map((item) => item.trim())
        .filter(Boolean)
    } else if (field.type === 'number') {
      payload[field.name] = String(value).trim()
        ? Number(value)
        : null
    } else if (field.type === 'datetime-local') {
      payload[field.name] = String(value).trim()
        ? new Date(String(value)).toISOString()
        : null
    } else {
      payload[field.name] = String(value).trim() || null
    }
  }

  return payload
}

function displayValue(value: unknown): string {
  if (value == null || value === '') return '—'
  if (Array.isArray(value)) return value.join(', ')
  if (typeof value === 'boolean') return value ? 'Yes' : 'No'
  return String(value)
}

function CareerSection({ section }: { section: Section }) {
  const [records, setRecords] = useState<CareerRecord[]>([])
  const [form, setForm] = useState<Record<string, string | boolean>>(
    emptyForm(section),
  )
  const [editingId, setEditingId] = useState<string | null>(null)
  const [loading, setLoading] = useState(true)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [expanded, setExpanded] = useState(false)
  const [formOpen, setFormOpen] = useState(false)

  const loadRecords = useCallback(async () => {
    setLoading(true)
    setError(null)

    try {
      setRecords(await getCareerRecords(section.resource))
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Unable to load records.')
    } finally {
      setLoading(false)
    }
  }, [section.resource])

  useEffect(() => {
    void loadRecords()
  }, [loadRecords])

  function startNew() {
    setEditingId(null)
    setForm(emptyForm(section))
    setFormOpen(true)
    setError(null)
  }

  function startEdit(record: CareerRecord) {
    setEditingId(record.id)
    setForm(recordToForm(section, record))
    setFormOpen(true)
    setError(null)
  }

  function cancelForm() {
    setFormOpen(false)
    setEditingId(null)
    setForm(emptyForm(section))
  }

    async function handleSave(event: FormEvent<HTMLFormElement>) {
        event.preventDefault()
        setSaving(true)
        setError(null)

    try {
      const payload = formToPayload(section, form)

      if (editingId) {
        await updateCareerRecord(section.resource, editingId, payload)
      } else {
        await createCareerRecord(section.resource, payload)
      }

      cancelForm()
      await loadRecords()
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Unable to save record.')
    } finally {
      setSaving(false)
    }
  }

  async function handleDelete(id: string) {
    if (!window.confirm('Delete this record? This cannot be undone.')) return

    setError(null)

    try {
      await deleteCareerRecord(section.resource, id)
      await loadRecords()
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Unable to delete record.')
    }
  }

  return (
    <section className="career-section">
      <div className="career-section-header">
        <div>
          <h2>{section.title}</h2>
          <p>{section.description}</p>
          <span className="career-count">
            {records.length} {records.length === 1 ? 'record' : 'records'}
          </span>
        </div>

        <div className="career-section-actions">
          <button
            type="button"
            className="career-secondary-button"
            onClick={() => setExpanded((value) => !value)}
          >
            {expanded ? 'Collapse' : 'View records'}
          </button>
          <button
            type="button"
            className="career-primary-button"
            onClick={startNew}
          >
            + Add
          </button>
        </div>
      </div>

      {error && (
        <div className="career-error" role="alert">
          {error}
        </div>
      )}

      {formOpen && (
        <form className="career-form" onSubmit={handleSave}>
          <h3>{editingId ? `Edit ${section.title}` : `Add ${section.title}`}</h3>

          <div className="career-form-grid">
            {section.fields.map((field) => (
              <div
                className={`career-field ${field.fullWidth ? 'full-width' : ''}`}
                key={field.name}
              >
                {field.type === 'checkbox' ? (
                  <label className="career-checkbox">
                    <input
                      type="checkbox"
                      checked={Boolean(form[field.name])}
                      onChange={(event) =>
                        setForm((previous) => ({
                          ...previous,
                          [field.name]: event.target.checked,
                        }))
                      }
                    />
                    {field.label}
                  </label>
                ) : (
                  <>
                    <label htmlFor={`${section.resource}-${field.name}`}>
                      {field.label}
                      {['company_name', 'job_title', 'name', 'institution', 'title', 'evidence_type'].includes(field.name) && (
                        <span> *</span>
                      )}
                    </label>

                    {field.type === 'textarea' ? (
                      <textarea
                        id={`${section.resource}-${field.name}`}
                        value={String(form[field.name] ?? '')}
                        onChange={(event) =>
                          setForm((previous) => ({
                            ...previous,
                            [field.name]: event.target.value,
                          }))
                        }
                        rows={3}
                      />
                    ) : field.type === 'select' ? (
                      <select
                        id={`${section.resource}-${field.name}`}
                        value={String(form[field.name] ?? '')}
                        onChange={(event) =>
                          setForm((previous) => ({
                            ...previous,
                            [field.name]: event.target.value,
                          }))
                        }
                      >
                        <option value="">Select...</option>
                        {field.options?.map((option) => (
                          <option value={option} key={option}>
                            {option.charAt(0).toUpperCase() + option.slice(1)}
                          </option>
                        ))}
                      </select>
                    ) : (
                      <input
                        id={`${section.resource}-${field.name}`}
                        type={field.type ?? 'text'}
                        step={field.type === 'number' ? '0.1' : undefined}
                        value={String(form[field.name] ?? '')}
                        onChange={(event) =>
                          setForm((previous) => ({
                            ...previous,
                            [field.name]: event.target.value,
                          }))
                        }
                      />
                    )}
                  </>
                )}
              </div>
            ))}
          </div>

          <div className="career-form-actions">
            <button
              type="button"
              className="career-secondary-button"
              onClick={cancelForm}
              disabled={saving}
            >
              Cancel
            </button>
            <button
              type="submit"
              className="career-primary-button"
              disabled={saving}
            >
              {saving ? 'Saving...' : editingId ? 'Update record' : 'Save record'}
            </button>
          </div>
        </form>
      )}

      {expanded && (
        <div className="career-record-list">
          {loading ? (
            <p className="career-muted">Loading records...</p>
          ) : records.length === 0 ? (
            <p className="career-muted">No records added yet.</p>
          ) : (
            records.map((record) => (
              <article className="career-record" key={record.id}>
                <div className="career-record-content">
                  <h3>
                    {displayValue(
                      record.name ??
                      record.company_name ??
                      record.institution ??
                      record.title,
                    )}
                  </h3>

                  <div className="career-record-details">
                    {section.fields.map((field) => {
                      const value = record[field.name]
                      if (value == null || value === '' ||
                          (Array.isArray(value) && value.length === 0)) {
                        return null
                      }

                      return (
                        <p key={field.name}>
                          <strong>{field.label}:</strong>{' '}
                          {displayValue(value)}
                        </p>
                      )
                    })}
                  </div>
                </div>

                <div className="career-record-actions">
                  <button
                    type="button"
                    className="career-secondary-button"
                    onClick={() => startEdit(record)}
                  >
                    Edit
                  </button>
                  <button
                    type="button"
                    className="career-delete-button"
                    onClick={() => void handleDelete(record.id)}
                  >
                    Delete
                  </button>
                </div>
              </article>
            ))
          )}
        </div>
      )}
    </section>
  )
}

export default function CareerData() {
  return (
    <section className="career-data">
      <div className="career-data-heading">
        <p className="eyebrow">YOUR PROFESSIONAL HISTORY</p>
        <h2>Career details</h2>
        <p>
          Build a structured record of your experience, skills,
          qualifications and supporting evidence.
        </p>
      </div>

      {sections.map((section) => (
        <CareerSection key={section.resource} section={section} />
      ))}
    </section>
  )
}
