import { api } from './client';
import type { RelationshipItem, CreateRelationshipRequest, RelationshipSuggestion } from '../types/relationship';

export function listRelationships(projectId: string) {
  return api.get<RelationshipItem[]>(`/api/projects/${projectId}/relationships`);
}

export function createRelationship(projectId: string, req: CreateRelationshipRequest) {
  return api.post<RelationshipItem>(`/api/projects/${projectId}/relationships`, req);
}

export function getSuggestions(projectId: string) {
  return api.get<RelationshipSuggestion[]>(
    `/api/projects/${projectId}/relationships/suggestions`,
  );
}
