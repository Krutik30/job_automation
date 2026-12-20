import type { Article } from '../types.ts'

export const RESUMES: Article[] = [
  {
    id: 'career-intelligence',
    title: 'Career Intelligence and evidence matching',
    category: 'resumes',
    summary: 'How a job\'s requirements are matched to your records, what counts as evidence, and why some requirements are never claimed.',
    keywords: ['evidence', 'matching', 'shown in your records', 'weak evidence', 'missing', 'evidence gap', 'why', 'recommendation', 'points', 'lexical'],
    availability: [
      { kind: 'implemented', text: 'Deterministic matching on your original text; works without AI.' },
      { kind: 'planned', text: 'Meaning-based ("possibly related") suggestions are not available; matching compares words.' },
    ],
    body: `For each job, the app compares the job's requirements with your records and sorts each requirement into one of three groups:

- **Shown in your records** — an employment line, project, certification, education entry or linked evidence states it.
- **Weak evidence** — it is only in your skills list. Add a contribution or evidence to strengthen it.
- **Missing — will not be claimed** — nothing shows it, only a tag matches it (tags are labels, not proof), or you marked it as learning or interested.

Missing requirements are **evidence gaps**. The resume never claims them; add them to your profile only if they are true.

**Recommendations.** Each record and contribution gets points from its original wording (requirements it shows, your track, recency, blueprint preferences). Points only order the list — they are not a chance of getting the job. **Why?** lists the reasons.

**What is approved evidence?** Your saved profile records, the contributions in your Career Library, evidence you linked, and answers you gave to *Needs your confirmation* questions. AI output is never evidence by itself.

**Limitation.** Matching compares words and known skill names, so *built data pipelines* does not match *ETL development*. Say it in your own words in the record if it is true.`,
    related: ['resume-selections', 'job-fit', 'career-tracks-tags'],
    screens: ['resume'],
  },
  {
    id: 'resume-blueprints',
    title: 'Resume Blueprints',
    category: 'resumes',
    summary: 'Saved defaults for a kind of resume — track, sections, length, counts, wording angle, preferences — used to start each job\'s selection.',
    keywords: ['blueprint', 'template', 'default', 'section order', 'length', 'prefer', 'exclude', 'duplicate'],
    availability: [{ kind: 'implemented', text: 'Create, duplicate, archive, make default, delete.' }],
    body: `Below the Career Library, **Resume Blueprints** store defaults such as a *Backend Engineer Resume* linked to your *Backend Engineering* track:

- the career track to favour, section order, target length (pages), number of roles, bullets per role, projects and skills;
- a preferred wording angle and whether approved wordings and AI rewording may be used;
- records, skills and tags to **prefer** or **exclude** — hints for recommendations, not hard filters.

A job's selection starts from the matching or default blueprint; you can change anything for that job. **Changing a blueprint does not change selections you already saved.**`,
    related: ['resume-selections', 'career-tracks-tags'],
    screens: ['profile'],
  },
  {
    id: 'resume-selections',
    title: 'Job-specific resume selections',
    category: 'resumes',
    summary: 'For each job you choose which contributions, projects, skills and wordings the resume may use. Only that selection is sent to the AI.',
    keywords: ['career selection', 'save selection', 'restore recommendations', 're-analyse', 'include', 'exclude', 'order', 'wording', 'snapshot', 'sections and length'],
    availability: [
      { kind: 'implemented', text: 'Recommendations, manual choices, ordering, wording choice, sections and length.' },
      { kind: 'optional', text: 'AI-assisted requirement extraction when AI is available.' },
    ],
    body: `Resume Studio → **1. Career selection** has three parts:

**A. Job requirements** grouped as shown / weak / missing (see [Career Intelligence](help:career-intelligence)).

**B. Recommended career evidence.** Recommended items are ticked. Tick or untick, reorder with ↑ ↓, open **Why?**, choose **Original wording** or an approved wording, and optionally add the record's description. Skills you marked as learning cannot be ticked.

**C. Sections and length.** Section order, pages, roles, bullets, projects, skills, and whether approved wordings and AI rewording are allowed.

**Your choices survive re-analysis.** **Re-analyse**, changing the blueprint or track, and **Re-read job description** recompute recommendations but keep what you chose. **Restore recommendations** drops your choices.

**Snapshots.** When a resume is generated, the selection is copied into the version. Later changes to the selection or profile never change that version: it says *selection changed* or *profile changed* so you can generate a new one. Approved versions and the resume attached to an application never change.

**Privacy.** Only the selected parts of your career, and evidence linked to them, are sent to the AI that writes the resume.`,
    related: ['resume-studio', 'career-intelligence', 'resume-blueprints', 'resume-versions'],
    screens: ['resume'],
  },
  {
    id: 'resume-studio',
    title: 'Resume Studio and Resume Readiness',
    category: 'resumes',
    summary: 'Generate a tailored resume from your selection, resolve claims that need confirmation, check Readiness and approve.',
    keywords: ['generate', 'tailored resume', 'needs your confirmation', 'unsupported', 'verified', 'approve', 'readiness', 'jd coverage', 'career story', 'editor'],
    availability: [
      { kind: 'implemented', text: 'Composition from your selection, claim validation, editing, readiness and approval.' },
      { kind: 'optional', text: 'AI rewording and summaries when AI is available; without AI the resume uses your own wording.' },
    ],
    body: `Choose a job (or **Open in Resume Studio** from its workspace), save a [selection](help:resume-selections), then **2. Generate tailored resume**. With a local model this can take a few minutes; you can keep working.

**Every claim is checked against your records:**

- *Verified* and *Rewritten from evidence* — supported.
- *Needs your confirmation* — answer the question (for example "Did you use Kafka at PayCo?"). Your answer is saved as evidence.
- *Unsupported — excluded* — removed. Unsupported claims block approval.

Edit any section in the **Editor**, compare versions, check **JD coverage** and the **Career story**, then **Approve**. Approved versions are read-only.

### Resume Readiness

The **Readiness** tab scores one version on how well it presents the evidence you selected:

| Part | Weight |
|---|---|
| Supported job requirements shown | 40 |
| Verified statements | 30 |
| Results communicated (numbers, outcomes) | 10 |
| Length close to the target | 20 |

It looks only at sections the resume actually shows, exactly as exported. Readiness is not Job Fit: see [Job Analysis and Job Fit](help:job-fit).`,
    troubleshooting: [
      { symptom: 'The resume cannot be approved', cause: 'Some claims need confirmation or are unsupported.', solution: 'Answer the confirmation questions or remove the claims.' },
      { symptom: 'Generation used my original wording only', cause: 'AI was unavailable, switched off on this server, or AI rewording is not allowed in the selection.', solution: 'This is expected. Edit wording in the Editor, or generate again when AI is available.' },
    ],
    related: ['resume-selections', 'resume-versions', 'job-fit'],
    screens: ['resume'],
  },
  {
    id: 'resume-versions',
    title: 'Resume versions and exports',
    category: 'resumes',
    summary: 'Every generation is a new version; exports are produced from the saved version so they match what you approved.',
    keywords: ['version', 'v1', 'compare', 'duplicate', 'export', 'pdf', 'word', 'docx', 'text', 'download', 'profile changed', 'selection changed'],
    availability: [{ kind: 'implemented', text: 'Versions, compare, duplicate, PDF / Word / text export.' }],
    body: `- Each generation creates a new version (v1, v2, …). **Duplicate** an approved version to edit a copy.
- **Compare** shows two versions side by side.
- **Preview & export** downloads **PDF**, **Word (.docx)**, **HTML** or **text**. The first export of a version's content is saved with a checksum; later downloads return that saved file unchanged (see [Resume Library](help:resume-library)).
- *Profile changed* — your profile was updated after generation. *Selection changed* — the job's selection was changed after generation. The version itself stays as it was; generate again to use the changes.
- Export follows the section order you chose in the selection.`,
    troubleshooting: [
      { symptom: 'Download does nothing on a phone', cause: 'The browser blocks downloads for this site.', solution: 'Allow downloads, or open the export in a new tab.' },
    ],
    related: ['resume-studio', 'application-approval', 'resume-library'],
    screens: ['resume'],
  },
  {
    id: 'resume-library',
    title: 'Resume Library and the Resume Store',
    category: 'resumes',
    summary: 'Every resume you generate is kept with the exact files that were saved, even after the job, application, blueprint or profile changes.',
    keywords: ['resume store', 'library', 'saved files', 'artifact', 'checksum', 'download', 'pdf', 'docx', 'html', 'submitted version', 'history', 'compare'],
    availability: [
      { kind: 'implemented', text: 'Library, search and filters, saved PDF / Word / HTML files, version history, compare, submitted-version marker.' },
      { kind: 'external', text: 'Where files are stored (database, server disk or a private object-storage bucket) is set by the administrator.' },
    ],
    body: `**Resume Library** (menu → Career) lists every resume version you generated — drafts, approved and earlier approved versions — searchable by company, job title and resume name, and filterable by date, application status and saved format.

**Exact files.** The first time a version is exported in a format, the file is saved with a checksum. Every later download returns that saved file byte for byte; it is never quietly re-created. If a saved file is missing or damaged you are told so instead of getting a new one.

- Approving a version saves its PDF, Word and HTML files automatically.
- Marking an application **submitted** records exactly which version (and files) you submitted.
- Editing a draft and exporting again saves a *new* file; the earlier one stays in **Saved files**.

**Nothing old changes.** A version keeps its content, career-selection snapshot and blueprint reference even if you later edit your profile, change the blueprint or selection, archive the job or withdraw the application. Removing a job keeps its resumes (marked *Job removed*).

**New version from an old one**: *Create a new version from this one* makes an editable copy; the original and its files are untouched.`,
    steps: [
      { title: 'Open Resume Library', detail: 'Search or filter to find a resume.', screen: 'library' },
      { title: 'Select a resume', detail: 'See its job, blueprint, selection revision, application and saved files.', screen: 'library' },
      { title: 'Preview or download', detail: 'Preview shows the saved HTML; downloads return the saved PDF or Word file.', screen: 'library' },
    ],
    faqs: [
      { q: 'Are resumes ever deleted automatically?', a: 'No. There is no automatic clean-up. Resumes and their files stay until a documented retention action is taken; a submitted resume cannot be removed by deleting its application.' },
    ],
    related: ['resume-versions', 'resume-studio', 'application-approval'],
    screens: ['library'],
  },
]
