import { api } from './client';
import type { SemanticRoleItem, ConfirmSemanticRoleRequest } from '../types/semantic';

export function listSemanticRoles(projectId: string, tableName: string) {
  return api.get<SemanticRoleItem[]>(
    `/api/projects/${projectId}/tables/${tableName}/semantic-roles`,
  );
}

export function confirmSemanticRole(
  projectId: string,
  tableName: string,
  req: ConfirmSemanticRoleRequest,
) {
  return api.put(`/api/projects/${projectId}/tables/${tableName}/semantic-roles`, req);
}

export function clearSemanticRole(
  projectId: string,
  tableName: string,
  columnName: string,
) {
  return api.del(
    `/api/projects/${projectId}/tables/${tableName}/semantic-roles/${columnName}`,
  );
}
