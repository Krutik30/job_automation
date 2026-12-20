/**
 * Help Centre content model. Articles are plain data (no React), so the
 * accuracy tests in help.test.ts can load them with Node alone.
 *
 * Writing rules (docs/frontend/HELP_CENTRE.md):
 * - describe only behaviour the app has today; label anything else with an
 *   `availability` entry (optional / planned / external);
 * - link other articles with `[text](help:article-id)`;
 * - no secrets, hostnames or admin-only procedures in articles without
 *   `adminOnly`.
 */

export type CategoryId = 'start' | 'career' | 'jobs' | 'resumes' | 'applications' | 'system' | 'support'

export interface Category {
  id: CategoryId
  title: string
  intro: string
}

/** implemented = works today · optional = works when configured or chosen ·
 *  planned = not available yet · external = needs something outside the app. */
export type Availability = 'implemented' | 'optional' | 'planned' | 'external'

export interface Step {
  title: string
  detail: string
  /** App screen where this step happens (hash route without #/). */
  screen?: string
}

export interface Faq {
  q: string
  a: string
}

export interface Trouble {
  symptom: string
  cause: string
  solution: string
}

export interface Article {
  /** Stable id, used in `#/help/<id>` links from the app. */
  id: string
  title: string
  category: CategoryId
  /** One or two sentences, shown in lists and search results. */
  summary: string
  /** Extra search terms (synonyms, setting names). */
  keywords: string[]
  /** What is available and how. Every article has at least one entry. */
  availability: Array<{ kind: Availability; text: string }>
  /** Markdown (the app's small renderer). */
  body: string
  steps?: Step[]
  faqs?: Faq[]
  troubleshooting?: Trouble[]
  /** Ids of related articles (must exist). */
  related: string[]
  /** App screens that link here with HelpLink. */
  screens?: string[]
  /** Shown to administrators only. */
  adminOnly?: boolean
}

export interface GlossaryEntry {
  term: string
  definition: string
  /** Article that explains it in full. */
  article?: string
}

export interface WorkflowNode {
  id: string
  label: string
  detail: string
  article: string
}
