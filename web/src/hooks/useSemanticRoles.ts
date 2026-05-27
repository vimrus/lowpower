import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import * as semanticApi from '../api/semantic';
import type { ConfirmSemanticRoleRequest } from '../types/semantic';

export function useSemanticRoles(projectId: string | undefined, tableName: string | undefined) {
  return useQuery({
    queryKey: ['semanticRoles', projectId, tableName],
    queryFn: () => semanticApi.listSemanticRoles(projectId!, tableName!),
    enabled: !!projectId && !!tableName,
  });
}

export function useConfirmSemanticRole(projectId: string, tableName: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (req: ConfirmSemanticRoleRequest) =>
      semanticApi.confirmSemanticRole(projectId, tableName, req),
    onSuccess: () =>
      qc.invalidateQueries({ queryKey: ['semanticRoles', projectId, tableName] }),
  });
}

export function useClearSemanticRole(projectId: string, tableName: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (columnName: string) =>
      semanticApi.clearSemanticRole(projectId, tableName, columnName),
    onSuccess: () =>
      qc.invalidateQueries({ queryKey: ['semanticRoles', projectId, tableName] }),
  });
}
