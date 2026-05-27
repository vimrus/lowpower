import { api } from './client';
import type { CreateProjectRequest, ProjectSummary } from '../types/project';

export function listProjects() {
  return api.get<ProjectSummary[]>('/api/projects');
}

export function getProject(id: string) {
  return api.get<ProjectSummary>(`/api/projects/${id}`);
}

export function createProject(req: CreateProjectRequest) {
  return api.post<ProjectSummary>('/api/projects', req);
}

export function deleteProject(id: string) {
  return api.del<{ deleted: boolean }>(`/api/projects/${id}`);
}
