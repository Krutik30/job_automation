/** Turn any thrown value into a user-facing sentence. */
export const errorMessage = (e: unknown, fallback: string) => (e instanceof Error && e.message ? e.message : fallback)
