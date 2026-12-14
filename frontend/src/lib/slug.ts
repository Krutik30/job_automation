/** GitHub-compatible heading anchor ("Job Fit Score and ranking" →
 *  "job-fit-score-and-ranking"), so guide links work on GitHub and in Help. */
export const slugify = (heading: string) =>
  heading.trim().toLowerCase().replace(/[^\p{L}\p{N}\s-]/gu, '').replace(/\s/g, '-')
