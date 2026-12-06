
export const careerResources = [
  'experiences',
  'projects',
  'skills',
  'education',
  'certifications',
  'evidence',
] as const

export type CareerResource = (typeof careerResources)[number]

export interface CareerRecord {
  id: string
  [key: string]: unknown
}

const API_BASE_URL = '/api/v1'

async function request<T>(url: string, options?: RequestInit): Promise<T> {
  const response = await fetch(`${API_BASE_URL}${url}`, {
    ...options,
    headers: {
      ...(options?.body ? { 'Content-Type': 'application/json' } : {}),
      ...options?.headers,
    },
  })

  if (!response.ok) {
    let message = `Request failed with status ${response.status}`

    try {
      const data = (await response.json()) as {
        message?: string
        error?: string
      }
      message = data.message || data.error || message
    } catch {
      // Keep the original HTTP error.
    }

    throw new Error(message)
  }

  return response.json() as Promise<T>
}

export function getCareerRecords(
  resource: CareerResource,
): Promise<CareerRecord[]> {
  return request<CareerRecord[]>(`/${resource}`)
}

export function createCareerRecord(
  resource: CareerResource,
  data: Record<string, unknown>,
): Promise<CareerRecord> {
  return request<CareerRecord>(`/${resource}`, {
    method: 'POST',
    body: JSON.stringify(data),
  })
}

export function updateCareerRecord(
  resource: CareerResource,
  id: string,
  data: Record<string, unknown>,
): Promise<CareerRecord> {
  return request<CareerRecord>(`/${resource}/${id}`, {
    method: 'PUT',
    body: JSON.stringify(data),
  })
}

export function deleteCareerRecord(
  resource: CareerResource,
  id: string,
): Promise<{ message: string }> {
  return request<{ message: string }>(`/${resource}/${id}`, {
    method: 'DELETE',
  })
}
