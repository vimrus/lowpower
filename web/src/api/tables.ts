import { api } from './client';
import type { TableInfo, TableProfile } from '../types/table';

export function listTables(projectId: string) {
  return api.get<TableInfo[]>(`/api/projects/${projectId}/tables`);
}

export function getTableProfile(projectId: string, tableName: string) {
  return api.get<TableProfile>(`/api/projects/${projectId}/tables/${tableName}/profile`);
}
