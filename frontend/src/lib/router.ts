import { useEffect, useState } from 'react'

/** Hash routes (no router dependency). Old single-page anchors keep working. */
export type Route = 'home' | 'discover' | 'saved' | 'applications' | 'resume' | 'interviews' | 'profile' | 'insights' | 'operations' | 'account' | 'users' | 'help' | 'system' | 'library'

const ROUTES: Route[] = ['home', 'discover', 'saved', 'applications', 'resume', 'interviews', 'profile', 'insights', 'operations', 'account', 'users', 'help', 'system', 'library']
const LEGACY: Record<string, Route> = {
  jobs: 'discover',
  'search-profiles': 'discover',
  sources: 'home',
  profile: 'profile',
  resume: 'resume',
}

export function parseRoute(hash: string): Route {
  const key = hash.replace(/^#\/?/, '').split(/[/?]/)[0]
  if ((ROUTES as string[]).includes(key)) return key as Route
  return LEGACY[key] ?? 'home'
}

export const href = (route: Route) => `#/${route}`

export function navigate(route: Route) {
  window.location.hash = `/${route}`
}

export function useRoute(): Route {
  const [route, setRoute] = useState<Route>(() => parseRoute(window.location.hash))
  useEffect(() => {
    const onHash = () => {
      setRoute(parseRoute(window.location.hash))
      window.scrollTo({ top: 0 })
    }
    window.addEventListener('hashchange', onHash)
    return () => window.removeEventListener('hashchange', onHash)
  }, [])
  return route
}

/** True while the media query matches (e.g. the three-panel desktop layout). */
export function useMediaQuery(query: string): boolean {
  const [matches, setMatches] = useState(() => window.matchMedia(query).matches)
  useEffect(() => {
    const list = window.matchMedia(query)
    const onChange = () => setMatches(list.matches)
    list.addEventListener('change', onChange)
    return () => list.removeEventListener('change', onChange)
  }, [query])
  return matches
}
