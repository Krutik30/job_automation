import type { Article, WorkflowNode } from '../types.ts'

/** The end-to-end flow, shown as the interactive diagram in Help. */
export const WORKFLOW: WorkflowNode[] = [
  { id: 'profile', label: 'Career profile', detail: 'Import your resume or type your roles, projects, skills, education and evidence. This is the only source the app writes from.', article: 'master-profile' },
  { id: 'library', label: 'Career Library', detail: 'Split roles into contributions, group them into tracks, tag them, link evidence and approve alternative wordings.', article: 'career-library' },
  { id: 'search', label: 'Search profiles', detail: 'Describe the roles, locations and skills you want. Discovery runs them twice a day and on demand.', article: 'job-discovery' },
  { id: 'fit', label: 'Ranked jobs', detail: 'Each job is analysed (AI when available, otherwise rules) and gets a Job Fit Score with a breakdown.', article: 'job-fit' },
  { id: 'selection', label: 'Career selection', detail: 'For one job, the app recommends which evidence to use. You tick, reorder, pick wordings and save.', article: 'resume-selections' },
  { id: 'resume', label: 'Resume Studio', detail: 'Generates a tailored resume from your saved selection; every claim is checked against your records. You edit and approve.', article: 'resume-studio' },
  { id: 'application', label: 'Application review', detail: 'Marking a job Interested prepares a package with the resume and a cover letter draft for you to approve.', article: 'application-approval' },
  { id: 'apply', label: 'You apply', detail: 'You open the employer page and submit yourself. The app never submits anything; you record that you applied.', article: 'tracking' },
]

export const START: Article[] = [
  {
    id: 'getting-started',
    title: 'Getting started',
    category: 'start',
    summary: 'The five things to do first, in order, so discovery and resumes work well.',
    keywords: ['first steps', 'setup', 'onboarding', 'new user', 'sign in', 'password'],
    availability: [{ kind: 'implemented', text: 'Everything in this article works without AI.' }],
    body: `Your account is created by the administrator of your Job Search OS. Sign in with the email and temporary password you received; you must choose a new password first.

Your workspace is private: other users — administrators included — cannot open your profile, jobs, resumes or applications.

> Each step makes the next one better. A thin profile gives weak rankings and short resumes.`,
    steps: [
      { title: 'Import or write your career profile', detail: 'Career profile → import an existing resume (PDF, Word or text), review each proposed record and save the ones that are right.', screen: 'profile' },
      { title: 'Complete the profile', detail: 'Add achievements with concrete results and the skills you actually used, in the role where you used them.', screen: 'profile' },
      { title: 'Create a search profile', detail: 'Discover → Manage → New search profile: titles, skills, locations, experience and exclusions.', screen: 'discover' },
      { title: 'Run discovery', detail: 'Click Discover now in the status bar, or wait for the next automatic run. Ranked jobs appear in Discover.', screen: 'discover' },
      { title: 'Decide about online AI (optional)', detail: 'Account → AI and privacy. Off by default: none of your data goes to an online provider unless you allow one.', screen: 'account' },
    ],
    related: ['application-overview', 'complete-workflow', 'master-profile', 'privacy-security'],
    screens: ['home'],
  },
  {
    id: 'application-overview',
    title: 'Application overview',
    category: 'start',
    summary: 'What Job Search OS does, what it never does, and where each part lives in the menu.',
    keywords: ['what is', 'menu', 'navigation', 'pwa', 'phone', 'install', 'offline'],
    availability: [
      { kind: 'implemented', text: 'Discovery, ranking, career library, resume composition, applications and tracking.' },
      { kind: 'optional', text: 'AI (private Ollama, compute nodes or online providers) improves analysis and writing when the server has it.' },
      { kind: 'planned', text: 'Interview Studio, follow-up reminders and contact tracking are not available yet.' },
    ],
    body: `Job Search OS is a private workspace that:

- **finds jobs** from job APIs, company applicant-tracking boards, permitted career pages and (when configured) web search;
- **ranks them** against your own career history with a Job Fit Score;
- **writes tailored resumes** in which every claim is backed by your records;
- **prepares applications** for you to review and approve.

**It never applies, sends or submits anything on your behalf.** Discovering a job does not create an application, and approving an application does not submit it.

The menu has three groups:

| Group | Pages |
|---|---|
| Job search | Home, Discover, Saved jobs, Applications |
| Career | Resume Studio, Interview Studio (planned), Career profile, Career insights |
| System | System configuration, Operations, Users (administrators), Account, Help |

On a phone, use the bar at the bottom and **☰ More**. The app can be installed from the browser menu (*Add to Home screen*). It needs a connection to its backend; when offline it says so instead of showing stale data.`,
    related: ['getting-started', 'complete-workflow', 'backend-and-deployment'],
  },
  {
    id: 'complete-workflow',
    title: 'Complete job search workflow',
    category: 'start',
    summary: 'From career profile to submitted application, step by step, with what happens automatically and what you decide.',
    keywords: ['flow', 'process', 'end to end', 'walkthrough', 'diagram'],
    availability: [
      { kind: 'implemented', text: 'Every step works without AI using rules; AI improves analysis and wording where available.' },
    ],
    body: `The diagram above is interactive: select a step to see what happens there and open its article.

**Automatic:** discovery runs, deduplication, job analysis and Job Fit, recommendations for each job, claim validation, application preparation after you mark a job Interested.

**Always yours:** what goes in your profile, which evidence each resume uses, approving wordings and resumes, approving applications and **submitting them on the employer's site**.`,
    steps: [
      { title: 'Build your career profile', detail: 'Import or type your history. Only approved records are used anywhere.', screen: 'profile' },
      { title: 'Organise the Career Library', detail: 'Contributions, tracks, tags, evidence links and approved wordings. Optional but makes recommendations much better.', screen: 'profile' },
      { title: 'Create Resume Blueprints', detail: 'Defaults for a kind of resume (track, sections, length). Optional.', screen: 'profile' },
      { title: 'Discover and rank jobs', detail: 'Search profiles run twice a day and on demand; each job gets a Job Fit Score.', screen: 'discover' },
      { title: 'Choose evidence for one job', detail: 'Resume Studio → 1. Career selection → review requirements and recommendations → Save selection.', screen: 'resume' },
      { title: 'Generate and approve the resume', detail: '2. Generate tailored resume → answer confirmations → check Readiness → Approve.', screen: 'resume' },
      { title: 'Review the application', detail: 'Mark the job Interested; the package (resume, cover letter draft, form details) appears in Applications. Approve it.', screen: 'applications' },
      { title: 'Apply yourself and record it', detail: 'Go to application page → submit on the employer site → I submitted it.', screen: 'applications' },
    ],
    related: ['getting-started', 'resume-selections', 'resume-studio', 'application-approval'],
  },
]
