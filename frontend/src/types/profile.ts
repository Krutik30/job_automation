export interface ProfileInput {
  full_name: string
  email: string
  headline: string
  professional_summary: string
  phone: string
  location: string
  linkedin_url: string
  github_url: string
  portfolio_url: string
}

export interface ProfileRequest {
  full_name: string
  email: string
  headline: string | null
  professional_summary: string | null
  phone: string | null
  location: string | null
  linkedin_url: string | null
  github_url: string | null
  portfolio_url: string | null
}

export interface UserProfile {
  id: string
  full_name: string
  email: string | null
  headline: string | null
  professional_summary: string | null
  phone: string | null
  location: string | null
  linkedin_url: string | null
  github_url: string | null
  portfolio_url: string | null
  created_at: string
  updated_at: string
}

export type ProfileStatus = 'idle' | 'loading' | 'saving' | 'success' | 'error'
