import { APPLICATIONS } from './articles/applications.ts'
import { CAREER } from './articles/career.ts'
import { JOBS } from './articles/jobs.ts'
import { RESUMES } from './articles/resumes.ts'
import { START, WORKFLOW } from './articles/start.ts'
import { SYSTEM } from './articles/system.ts'
import type { Article, Category, GlossaryEntry } from './types.ts'

export { WORKFLOW }

export const CATEGORIES: Category[] = [
  { id: 'start', title: 'Getting started', intro: 'What the app does and the order to do things in.' },
  { id: 'career', title: 'Your career', intro: 'The profile and library everything is written from.' },
  { id: 'jobs', title: 'Finding jobs', intro: 'Search profiles, discovery and Job Fit.' },
  { id: 'resumes', title: 'Resumes', intro: 'Evidence matching, blueprints, selections, Resume Studio and exports.' },
  { id: 'applications', title: 'Applications', intro: 'Review, approval, cover letters and tracking.' },
  { id: 'system', title: 'AI, deployment and privacy', intro: 'Where AI runs, how servers are set up, and how your data is protected.' },
  { id: 'support', title: 'Troubleshooting', intro: 'Problems and frequent questions.' },
]

/** All articles, in reading order. */
export const ARTICLES: Article[] = [...START, ...CAREER, ...JOBS, ...RESUMES, ...APPLICATIONS, ...SYSTEM]

export const articleById = (id: string): Article | undefined => ARTICLES.find((a) => a.id === id)

export const GLOSSARY: GlossaryEntry[] = [
  { term: 'Approved wording', definition: 'A presentation variant of a contribution that you approved. It changes how a line reads, never what it proves.', article: 'career-library' },
  { term: 'Backend', definition: 'The server (API and database) the app talks to. Each backend has its own data, accounts and AI configuration.', article: 'backend-and-deployment' },
  { term: 'Blueprint', definition: 'Saved defaults for a kind of resume: track, sections, length and preferences.', article: 'resume-blueprints' },
  { term: 'Career Library', definition: 'Your profile as reusable pieces: contributions, tracks, tags, evidence links and wordings.', article: 'career-library' },
  { term: 'Career selection', definition: 'The evidence, order, wordings and sections chosen for one job\'s resume.', article: 'resume-selections' },
  { term: 'Career track', definition: 'A view of your career such as Backend Engineering. A label, not a separate profile and not proof.', article: 'career-tracks-tags' },
  { term: 'Compute node', definition: 'A computer running Ollama and the worker program that connects outbound to the backend to run AI tasks.', article: 'ai-gateway' },
  { term: 'Consent (online AI)', definition: 'Your per-provider permission for career data to be sent to an online AI provider. Off by default.', article: 'privacy-security' },
  { term: 'Contribution', definition: 'One line of work under a role or project, for example "API development".', article: 'career-library' },
  { term: 'Deployment profile', definition: 'How a server is deployed (Local Development, Cloud Lightweight, Cloud with External AI, Portable Compute).', article: 'backend-and-deployment' },
  { term: 'Discovery', definition: 'Automatic collection of jobs for your search profiles, twice a day and on demand.', article: 'job-discovery' },
  { term: 'Evidence gap', definition: 'A job requirement nothing in your records shows. It lowers Job Fit and is never claimed in a resume.', article: 'career-intelligence' },
  { term: 'Job Fit Score', definition: '0–100: how well your evidence matches a job\'s requirements.', article: 'job-fit' },
  { term: 'JD analysis', definition: 'The skills, experience and responsibilities extracted from a job description.', article: 'job-fit' },
  { term: 'Measured value', definition: 'In diagnostics: read from the running server just now, as opposed to a configured value.', article: 'backend-and-deployment' },
  { term: 'Resume Readiness', definition: 'How well one resume version communicates the evidence you selected (requirements shown, verified statements, results, length).', article: 'resume-studio' },
  { term: 'Review package', definition: 'Everything for one application: job, skill comparison, resume, cover letter draft and form details.', article: 'application-approval' },
  { term: 'Rules-only', definition: 'The result produced without AI. Every feature has one.', article: 'ai-gateway' },
  { term: 'Search profile', definition: 'A named search: titles, skills, locations, experience and exclusions.', article: 'job-discovery' },
  { term: 'Selection snapshot', definition: 'A copy of the career selection stored in a resume version so later changes never alter it.', article: 'resume-selections' },
  { term: 'Strict route', definition: 'An AI route limited to one provider; it never falls back to another provider.', article: 'ai-gateway' },
  { term: 'Tag', definition: 'A searchable label on a record or contribution. Not proof of a skill.', article: 'career-tracks-tags' },
]
