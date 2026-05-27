import { api } from './client';
import type { MetricItem, DimensionItem } from '../types/metric';

export function listMetrics(projectId: string) {
  return api.get<MetricItem[]>(`/api/projects/${projectId}/metrics`);
}

export function listDimensions(projectId: string) {
  return api.get<DimensionItem[]>(`/api/projects/${projectId}/dimensions`);
}
