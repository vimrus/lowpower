import { useQuery } from '@tanstack/react-query';
import * as tablesApi from '../api/tables';

export function useTables(projectId: string | undefined) {
  return useQuery({
    queryKey: ['tables', projectId],
    queryFn: () => tablesApi.listTables(projectId!),
    enabled: !!projectId,
  });
}

export function useTableProfile(projectId: string | undefined, tableName: string | undefined) {
  return useQuery({
    queryKey: ['tableProfile', projectId, tableName],
    queryFn: () => tablesApi.getTableProfile(projectId!, tableName!),
    enabled: !!projectId && !!tableName,
  });
}
