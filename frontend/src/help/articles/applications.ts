import type { Article } from '../types.ts'

export const APPLICATIONS: Article[] = [
  {
    id: 'application-approval',
    title: 'Application preparation and approval',
    category: 'applications',
    summary: 'Marking a job Interested prepares a review package. You approve it, then submit on the employer\'s site yourself.',
    keywords: ['interested', 'prepare application', 'review package', 'approve', 'go to application page', 'i submitted it', 'withdraw', 'auto prepare'],
    availability: [
      { kind: 'implemented', text: 'Preparation, review, approval and self-reported submission.' },
      { kind: 'implemented', text: 'By design, the app never fills in or submits employer forms: you do that on the employer\'s site.' },
    ],
    body: `Marking a job **☆ Interested** (or **Prepare application** in its workspace) prepares an application in the background. Whether Interested prepares automatically is a setting in **Account** (the administrator sets the default).

\`\`\`text
Preparing ─▶ Ready for review ─▶ Approved ─▶ Applying ─▶ Submitted
                                                    └──▶ Withdrawn
\`\`\`

The **review package** contains the job, your skill comparison with evidence, the tailored resume, the [cover letter draft](help:cover-letters) and details an application form may ask for.

> The app never submits an application. **Go to application page** opens the employer's own page; you fill in and submit the form. Then click **I submitted it** — the record is marked *self-reported*.`,
    steps: [
      { title: 'Mark the job Interested', detail: 'From Discover, Saved jobs or the job workspace.', screen: 'discover' },
      { title: 'Open the application', detail: 'Applications lists it as Preparing, then Ready for review.', screen: 'applications' },
      { title: 'Fix blockers and approve', detail: 'Usually claims that need your confirmation in the resume.', screen: 'applications' },
      { title: 'Submit on the employer site', detail: 'Go to application page, fill in and submit the form yourself.', screen: 'applications' },
      { title: 'Record it', detail: 'I submitted it (or Withdraw if you change your mind).', screen: 'applications' },
    ],
    related: ['cover-letters', 'resume-studio', 'tracking'],
    screens: ['applications'],
  },
  {
    id: 'cover-letters',
    title: 'Cover letters',
    category: 'applications',
    summary: 'Each application gets a cover letter draft written by rules from verified data only. You edit it before approving.',
    keywords: ['cover letter', 'letter', 'draft', 'rules'],
    availability: [
      { kind: 'implemented', text: 'Rules-based draft from verified data; editable in the review.' },
      { kind: 'planned', text: 'AI-written cover letters are not available.' },
    ],
    body: `The draft uses your name, contact details and headline, and the job's required skills you have **demonstrated**, with the experience that shows them. It never mentions skills you are only learning or that are missing.

Edit it freely in the application review before approving. Because it is written by rules, it works the same with or without AI on the server.`,
    related: ['application-approval', 'career-intelligence'],
    screens: ['applications'],
  },
  {
    id: 'tracking',
    title: 'Application and interview tracking',
    category: 'applications',
    summary: 'Statuses, dates, notes and insights are shown when you open the app. There are no emails or push notifications.',
    keywords: ['status', 'history', 'notes', 'notifications', 'reminders', 'interview', 'interview studio', 'career insights', 'follow up'],
    availability: [
      { kind: 'implemented', text: 'Application statuses with dates, job notes and history, Career insights.' },
      { kind: 'planned', text: 'Interview Studio, follow-up reminders, contact tracking and notifications are not available yet.' },
    ],
    body: `- **Applications** lists every application by status — *Preparing, Ready for review, Approved, Applying, Submitted, Withdrawn* — with the date of each step.
- Each **job workspace** keeps its status, notes and history. Use notes for interview dates and follow-ups.
- **Home** shows your strongest matches and newly discovered jobs; the Discover status bar shows the last discovery run.
- **Career insights** shows the skills employers ask for most in your jobs and where your profile has gaps.

**Interview preparation** until Interview Studio exists: use the job's JD analysis and fit breakdown (likely topics), your approved resume (be ready to defend every line) and the job's notes.`,
    related: ['application-approval', 'job-fit'],
    screens: ['applications', 'interviews'],
  },
]
