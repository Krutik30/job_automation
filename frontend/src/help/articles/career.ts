import type { Article } from '../types.ts'

export const CAREER: Article[] = [
  {
    id: 'master-profile',
    title: 'Master Career Profile',
    category: 'career',
    summary: 'Your single source of truth: personal details, roles, achievements, projects, skills, education, certifications and evidence.',
    keywords: ['career profile', 'resume import', 'upload resume', 'pdf', 'docx', 'experience', 'achievements', 'skills', 'evidence', 'basic extraction'],
    availability: [
      { kind: 'implemented', text: 'Manual editing and basic (rules) import of PDF, Word (.docx) and text resumes.' },
      { kind: 'optional', text: 'Extract with AI needs AI on the server; basic extraction is always available.' },
    ],
    body: `Everything the app writes — rankings, resumes, cover letters — comes from this profile. Nothing is invented: dates, numbers and achievements come only from your records or your own edits.

**Importing a resume.** Career profile → *Import records from an existing resume*. Upload a PDF, Word (.docx) or text file up to 8 MB, or paste text. Choose **Extract with AI** or **Basic extraction (no AI)**. Then review each proposed record:

- confident new records start ticked; untick what you don't want;
- **Check this** means something was not found word-for-word in your resume;
- **Already in your profile** is never added twice; tick **Replace the existing record** only to overwrite it.

**Save N approved** adds only approved records. Scanned PDFs (images) and old \`.doc\` files cannot be read.

**Skills are evidence-based.** A skill is *demonstrated* only when an experience or project shows you used it. Listed-only skills are *partial*; skills you are learning are never counted as experience.

| Status | Meaning | Used in resumes |
|---|---|---|
| Demonstrated | Shown in an experience or project | Yes |
| Partial | Only in the skills list | Only where supported |
| Missing | Asked for by a job, not in your profile | Never claimed |
| Learning / interested | Marked as learning | Never as experience |`,
    faqs: [
      { q: 'Can I delete the uploaded file?', a: 'Yes. Delete original file removes only the file; Delete import removes the file, text and review. Records you already saved stay in your profile.' },
      { q: 'Does re-importing duplicate my lines?', a: 'No. Re-importing with Replace adds only new lines, skips lines you have reworded since, and brings back archived lines as the same contribution.' },
    ],
    troubleshooting: [
      { symptom: 'PDF has no selectable text', cause: 'The PDF is a scanned image.', solution: 'Upload the .docx or paste the text.' },
      { symptom: 'AI extraction failed or is not offered', cause: 'AI is unavailable or switched off on this server.', solution: 'Use Basic extraction (no AI) and check every field.' },
    ],
    related: ['career-library', 'career-intelligence', 'getting-started'],
    screens: ['profile'],
  },
  {
    id: 'career-library',
    title: 'Career Library and contributions',
    category: 'career',
    summary: 'Your roles split into individual contributions you can tag, archive, link to evidence and word differently for different jobs.',
    keywords: ['contribution', 'archive', 'presentation variant', 'wording', 'approved wording', 'draft with ai', 'evidence link'],
    availability: [
      { kind: 'implemented', text: 'Contributions, archiving, evidence links and hand-written wordings.' },
      { kind: 'optional', text: 'Draft with AI needs AI on the server and, for online providers, your consent.' },
    ],
    body: `Below your personal details, **Career Library** shows your profile as reusable pieces. Expand a job or project (▸) to see each **contribution** — for example *API development* and *database migration* under the same job.

- **Add, edit or Archive** a contribution. Archived lines stay out of resumes without being lost. Lines you remove in the profile form are archived, not deleted.
- **Editing a line** keeps the same contribution with its tags, tracks, evidence and wordings; its approved wordings go back to *draft* for you to re-check.
- **Supporting evidence**: in **Organise**, link evidence (links, documents, notes) to the record or contribution it supports.

**Presentation variants** (*Organise & wordings*) are other wordings of the same work for a given angle, such as *Backend* or *Data engineering*. The original fact is shown above and never changes.

- You approve every wording. **AI never approves anything.**
- A wording that adds numbers not in the original cannot be approved; other new terms are flagged.
- Choosing a wording changes how a line reads, not what it proves: matching always uses the original text.`,
    related: ['career-tracks-tags', 'master-profile', 'resume-selections'],
    screens: ['profile'],
  },
  {
    id: 'career-tracks-tags',
    title: 'Career Tracks and Tags',
    category: 'career',
    summary: 'Tracks are views of your career (Backend, Data…); tags are searchable labels. Neither is proof of a skill.',
    keywords: ['track', 'tag', 'primary', 'secondary', 'default track', 'organise', 'label'],
    availability: [{ kind: 'implemented', text: 'Tracks, tags and their use in recommendations.' }],
    body: `**Career Tracks** (*Backend Engineering*, *Data Engineering*, …) are views, not separate profiles. Create them under **Manage tracks** (suggestions are offered) and mark one as default (★). In **Organise**, tick the tracks a record or contribution belongs to and choose *primary* or *secondary*. One contribution can be in many tracks; nothing is copied.

**Tags** are labels in categories (technical skill, responsibility, domain, capability, work type, relevance, preference). The same tag is never created twice.

> A tag or track is a label, not proof. A job requirement matched only by a tag is shown as *missing* and is never claimed in a resume.

Tracks matter when you compose a resume: a blueprint or a job's selection can favour a track, and items in that track get a higher recommendation.`,
    related: ['career-library', 'resume-blueprints', 'career-intelligence'],
    screens: ['profile'],
  },
]
