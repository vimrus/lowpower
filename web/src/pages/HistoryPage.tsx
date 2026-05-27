import { useParams } from 'react-router-dom';
import { useQuery } from '@tanstack/react-query';
import { listAnalyses, getAnalysisDetail } from '../api/analyses';
import { LoadingSpinner } from '../components/common/LoadingSpinner';
import { ErrorState } from '../components/common/ErrorState';
import { EmptyState } from '../components/common/EmptyState';
import { useState } from 'react';
import type { AnalysisDetail } from '../types/analysis';

export function HistoryPage() {
  const { projectId } = useParams<{ projectId: string }>();
  const { data: analyses, isLoading, error } = useQuery({
    queryKey: ['analyses', projectId],
    queryFn: () => listAnalyses(projectId!),
    enabled: !!projectId,
  });
  const [detail, setDetail] = useState<AnalysisDetail | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);

  async function viewDetail(analysisId: string) {
    if (!projectId) return;
    setLoadingDetail(true);
    try {
      const d = await getAnalysisDetail(projectId, analysisId);
      setDetail(d);
    } catch {
      setDetail(null);
    } finally {
      setLoadingDetail(false);
    }
  }

  if (isLoading) return <LoadingSpinner />;
  if (error) return <ErrorState message={error.message} />;

  return (
    <div className="p-6">
      <h1 className="text-xl font-bold mb-6">分析历史</h1>

      {(!analyses || analyses.length === 0) && <EmptyState title="暂无分析记录" />}
      <div className="space-y-2 max-w-2xl">
        {analyses?.map((a) => (
          <div
            key={a.id}
            className="bg-white border border-gray-200 rounded-lg p-4 cursor-pointer hover:border-indigo-300 transition-colors"
            onClick={() => viewDetail(a.id)}
          >
            <div className="flex items-center justify-between">
              <span className="font-medium text-sm">
                {a.question || a.analysis_type}
              </span>
              <span className="text-xs text-gray-400">{a.created_at}</span>
            </div>
          </div>
        ))}
      </div>

      {loadingDetail && <LoadingSpinner text="加载详情..." />}
      {detail && (
        <div className="mt-6 bg-white border rounded-lg p-6 space-y-4 max-w-2xl">
          <h2 className="font-bold">分析详情</h2>
          {detail.sql && (
            <div>
              <h3 className="text-sm font-medium text-gray-500 mb-1">SQL</h3>
              <pre className="bg-gray-900 text-gray-100 rounded p-3 text-xs overflow-x-auto">
                {detail.sql}
              </pre>
            </div>
          )}
          {detail.results.length > 0 && (
            <div>
              <h3 className="text-sm font-medium text-gray-500 mb-1">
                结果 ({detail.results.length} 行)
              </h3>
              <div className="max-h-60 overflow-y-auto space-y-1">
                {detail.results.map((r, i) => (
                  <pre key={i} className="text-xs bg-gray-50 p-2 rounded">{r}</pre>
                ))}
              </div>
            </div>
          )}
          <button
            onClick={() => setDetail(null)}
            className="text-sm text-gray-500 hover:text-gray-700"
          >
            关闭
          </button>
        </div>
      )}
    </div>
  );
}
