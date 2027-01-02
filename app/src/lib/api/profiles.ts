import type { CreateProfile, ProfileDto, ProfileList, UpdateProfile } from '@/types/api';
import { api } from './client';

// The `/api/v1/profiles` endpoints (docs/permissions.md). They are for whoever manages the team.

const path = (id: string) => `/api/v1/profiles/${encodeURIComponent(id)}`;

/** Every profile: the ones that come with Taskel first. */
export function listProfiles(): Promise<ProfileList> {
  return api<ProfileList>('/api/v1/profiles');
}

export function createProfile(body: CreateProfile): Promise<ProfileDto> {
  return api<ProfileDto>('/api/v1/profiles', { method: 'POST', body });
}

export function updateProfile(id: string, body: UpdateProfile): Promise<ProfileDto> {
  return api<ProfileDto>(path(id), { method: 'PATCH', body });
}

export function deleteProfile(id: string): Promise<void> {
  return api<void>(path(id), { method: 'DELETE' });
}
