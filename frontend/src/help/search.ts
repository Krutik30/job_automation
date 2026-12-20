import type { Article, GlossaryEntry } from './types.ts'

/** Plain text of everything searchable in an article. */
export function articleText(a: Article): string {
  return [
    a.title,
    a.summary,
    a.keywords.join(' '),
    a.body,
    ...(a.steps ?? []).flatMap((s) => [s.title, s.detail]),
    ...(a.faqs ?? []).flatMap((f) => [f.q, f.a]),
    ...(a.troubleshooting ?? []).flatMap((t) => [t.symptom, t.cause, t.solution]),
  ].join('\n')
}

export const normalize = (s: string) =>
  s.toLowerCase().normalize('NFKD').replace(/[\u0300-\u036f]/g, '').replace(/[^\p{L}\p{N}\s-]/gu, ' ')

export interface Hit {
  article: Article
  score: number
  /** Short text around the first match in the body, for the result list. */
  snippet: string
}

/**
 * Rank articles for a query. Every word must appear somewhere in the
 * article; title and keyword matches rank higher than body matches.
 */
export function searchArticles(articles: Article[], query: string, limit = 20): Hit[] {
  const words = normalize(query).split(/\s+/).filter((w) => w.length > 1)
  if (!words.length) return []
  const hits: Hit[] = []
  for (const article of articles) {
    const title = normalize(article.title)
    const keys = normalize(`${article.keywords.join(' ')} ${article.summary}`)
    const all = normalize(articleText(article))
    if (!words.every((w) => all.includes(w))) continue
    let score = 0
    for (const w of words) {
      if (title.includes(w)) score += 10
      if (keys.includes(w)) score += 4
      score += Math.min(all.split(w).length - 1, 5)
    }
    if (title.includes(words.join(' '))) score += 15
    hits.push({ article, score, snippet: snippet(articleText(article), words[0]) })
  }
  return hits.sort((a, b) => b.score - a.score || a.article.title.localeCompare(b.article.title)).slice(0, limit)
}

function snippet(text: string, word: string): string {
  const plain = text.replace(/[*`#>|]/g, '').replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/\s+/g, ' ')
  const at = normalize(plain).indexOf(word)
  if (at < 0) return plain.slice(0, 140)
  const start = Math.max(0, at - 60)
  return `${start > 0 ? '…' : ''}${plain.slice(start, start + 160).trim()}…`
}

export function searchGlossary(glossary: GlossaryEntry[], query: string): GlossaryEntry[] {
  const q = normalize(query).trim()
  if (q.length < 2) return []
  return glossary.filter((g) => normalize(`${g.term} ${g.definition}`).includes(q))
}

/** `[text](help:id)` targets in a Markdown body. */
export function articleLinks(body: string): string[] {
  return [...body.matchAll(/\]\(help:([\w-]+)\)/g)].map((m) => m[1])
}
