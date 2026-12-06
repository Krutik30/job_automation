import type { UserProfile, ProfileRequest } from '../types/profile'

const API_BASE_URL = '/api/v1'

export interface HealthResponse {
  status: string
  application: string
  version: string
}

interface ApiErrorResponse {
  error?: string
  message?: string
}

async function handleResponse<T>(response: Response): Promise<T> {
  if (!response.ok) {
    let message = `Request failed with status ${response.status}`

    try {
      const data = (await response.json()) as ApiErrorResponse
      message = data.message || data.error || message
    } catch {
      // Keep the original HTTP error message.
    }

    throw new Error(message)
  }

  return response.json() as Promise<T>
}

export async function getHealth(): Promise<HealthResponse> {
  const response = await fetch(`${API_BASE_URL}/health`)
  return handleResponse<HealthResponse>(response)
}

export async function getProfile(): Promise<UserProfile | null> {
  const response = await fetch(`${API_BASE_URL}/profile`)
  return handleResponse<UserProfile | null>(response)
}

export async function createProfile(
  input: ProfileRequest,
): Promise<UserProfile> {
  const response = await fetch(`${API_BASE_URL}/profile`, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
    },
    body: JSON.stringify(input),
  })

  return handleResponse<UserProfile>(response)
}

export async function updateProfile(
  input: ProfileRequest,
): Promise<UserProfile> {
  const response = await fetch(`${API_BASE_URL}/profile`, {
    method: 'PUT',
    headers: {
      'Content-Type': 'application/json',
    },
    body: JSON.stringify(input),
  })

  return handleResponse<UserProfile>(response)
}
