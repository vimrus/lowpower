import { api } from './client';

export function exportReport(projectId: string) {
  return api.post<{ markdown: string }>(`/api/projects/${projectId}/reports/export`);
}
