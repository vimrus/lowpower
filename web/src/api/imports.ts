import type { ImportResponse } from '../types/import';

export async function* importLocal(
  projectId: string,
  path: string,
  table: string,
): AsyncGenerator<{ type: string; data: unknown }> {
  const res = await fetch(`/api/projects/${projectId}/import-local`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, table }),
  });
  if (!res.ok) throw new Error('import failed');
  yield { type: 'done', data: await res.json() };
}

export async function importFile(
  projectId: string,
  table: string,
  file: File,
): Promise<ImportResponse> {
  const form = new FormData();
  form.append('table', table);
  form.append('file', file);
  const res = await fetch(`/api/projects/${projectId}/import`, {
    method: 'POST',
    body: form,
  });
  if (!res.ok) throw new Error('import failed');
  return res.json();
}
