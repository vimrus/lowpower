import { api } from './client';
import type { AnalysisRunSummary, AnalysisDetail } from '../types/analysis';

export function listAnalyses(projectId: string) {
  return api.get<AnalysisRunSummary[]>(`/api/projects/${projectId}/analyses`);
}

export function getAnalysisDetail(projectId: string, analysisId: string) {
  return api.get<AnalysisDetail>(`/api/projects/${projectId}/analyses/${analysisId}`);
}
