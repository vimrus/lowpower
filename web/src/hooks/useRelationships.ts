import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import * as relApi from '../api/relationships';
import type { CreateRelationshipRequest } from '../types/relationship';

export function useRelationships(projectId: string | undefined) {
  return useQuery({
    queryKey: ['relationships', projectId],
    queryFn: () => relApi.listRelationships(projectId!),
    enabled: !!projectId,
  });
}

export function useCreateRelationship(projectId: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (req: CreateRelationshipRequest) =>
      relApi.createRelationship(projectId, req),
    onSuccess: () =>
      qc.invalidateQueries({ queryKey: ['relationships', projectId] }),
  });
}
