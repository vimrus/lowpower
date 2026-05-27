import { useState } from 'react';
import { useParams, useNavigate } from 'react-router-dom';
import { importFile } from '../api/imports';

export function ImportPage() {
  const { projectId } = useParams<{ projectId: string }>();
  const navigate = useNavigate();
  const [table, setTable] = useState('');
  const [file, setFile] = useState<File | null>(null);
  const [uploading, setUploading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [localPath, setLocalPath] = useState('');
  const [localTableName, setLocalTableName] = useState('');

  async function handleUpload(e: React.FormEvent) {
    e.preventDefault();
    if (!file || !table.trim() || !projectId) return;
    setUploading(true);
    setError(null);
    try {
      await importFile(projectId, table.trim(), file);
      navigate(`/projects/${projectId}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'import failed');
    } finally {
      setUploading(false);
    }
  }

  async function handleLocalImport(e: React.FormEvent) {
    e.preventDefault();
    if (!projectId || !localPath.trim() || !localTableName.trim()) return;
    setUploading(true);
    setError(null);
    try {
      const res = await fetch(`/api/projects/${projectId}/import-local`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ path: localPath.trim(), table: localTableName.trim() }),
      });
      if (!res.ok) throw new Error('import failed');
      navigate(`/projects/${projectId}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'import failed');
    } finally {
      setUploading(false);
    }
  }

  return (
    <div className="p-6">
      <h1 className="text-xl font-bold mb-6">导入数据</h1>

      {error && (
        <div className="bg-red-50 border border-red-200 rounded-lg p-4 text-red-700 text-sm mb-6">
          {error}
        </div>
      )}

      <div className="grid gap-6 grid-cols-1 lg:grid-cols-2 max-w-2xl">
        <section className="bg-white border rounded-lg p-6">
          <h2 className="font-semibold mb-4">上传文件</h2>
          <form onSubmit={handleUpload} className="space-y-4">
            <div>
              <label className="block text-sm font-medium text-gray-700 mb-1">表名</label>
              <input
                type="text"
                value={table}
                onChange={(e) => setTable(e.target.value)}
                className="w-full border border-gray-300 rounded-lg px-3 py-2 text-sm focus:outline-none focus:ring-2 focus:ring-indigo-500"
                placeholder="my_table"
              />
            </div>
            <div>
              <label className="block text-sm font-medium text-gray-700 mb-1">文件</label>
              <input
                type="file"
                accept=".csv,.tsv,.txt"
                onChange={(e) => setFile(e.target.files?.[0] || null)}
                className="w-full text-sm"
              />
            </div>
            <button
              type="submit"
              disabled={uploading || !file || !table.trim()}
              className="bg-indigo-600 text-white px-4 py-2 rounded-lg text-sm disabled:opacity-50 hover:bg-indigo-700 transition-colors"
            >
              {uploading ? '导入中...' : '上传并导入'}
            </button>
          </form>
        </section>

        <section className="bg-white border rounded-lg p-6">
          <h2 className="font-semibold mb-4">从本地路径导入（大文件推荐）</h2>
          <form onSubmit={handleLocalImport} className="space-y-4">
            <div>
              <label className="block text-sm font-medium text-gray-700 mb-1">表名</label>
              <input
                type="text"
                value={localTableName}
                onChange={(e) => setLocalTableName(e.target.value)}
                className="w-full border border-gray-300 rounded-lg px-3 py-2 text-sm focus:outline-none focus:ring-2 focus:ring-indigo-500"
              />
            </div>
            <div>
              <label className="block text-sm font-medium text-gray-700 mb-1">文件路径</label>
              <input
                type="text"
                value={localPath}
                onChange={(e) => setLocalPath(e.target.value)}
                className="w-full border border-gray-300 rounded-lg px-3 py-2 text-sm focus:outline-none focus:ring-2 focus:ring-indigo-500"
                placeholder="/data/my_file.csv"
              />
            </div>
            <button
              type="submit"
              disabled={uploading || !localPath.trim() || !localTableName.trim()}
              className="bg-indigo-600 text-white px-4 py-2 rounded-lg text-sm disabled:opacity-50 hover:bg-indigo-700 transition-colors"
            >
              {uploading ? '导入中...' : '从路径导入'}
            </button>
          </form>
        </section>
      </div>
    </div>
  );
}
