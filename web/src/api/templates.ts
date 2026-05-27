import { api } from './client';
import type { TemplateResult } from '../types/streaming';

export function runTemplate(
  projectId: string,
  kind: string,
  params: Record<string, unknown>,
) {
  return api.post<TemplateResult>(
    `/api/projects/${projectId}/template/${kind}`,
    params,
  );
}
