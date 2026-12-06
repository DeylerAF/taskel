import type { CreateProject, ProjectDto, ProjectList, UpdateProject } from '@/types/api';
import { api } from './client';
import { queryString } from './query';

// The `/api/v1/projects` endpoints of milestone M2 (docs/milestones/M2-work-and-mcp.md, API). Staff only. A project is
// addressed by its key (`WEB`).

/** Filters of `GET /projects`. `archived: true` lists the archived projects only, `false` the others. */
export type ProjectFilters = {
  q?: string;
  client_id?: string;
  archived?: boolean;
  limit?: number;
  offset?: number;
};

export function listProjects(filters: ProjectFilters): Promise<ProjectList> {
  return api<ProjectList>(`/api/v1/projects${queryString(filters)}`);
}

export function getProject(key: string): Promise<ProjectDto> {
  return api<ProjectDto>(`/api/v1/projects/${encodeURIComponent(key)}`);
}

export function createProject(body: CreateProject): Promise<ProjectDto> {
  return api<ProjectDto>('/api/v1/projects', { method: 'POST', body });
}

export function updateProject(key: string, body: UpdateProject): Promise<ProjectDto> {
  return api<ProjectDto>(`/api/v1/projects/${encodeURIComponent(key)}`, {
    method: 'PATCH',
    body,
  });
}
