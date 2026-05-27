import { useParams } from 'react-router-dom';
import { useProject } from '../hooks/useProjects';
import { useTables } from '../hooks/useTables';
import { LoadingSpinner } from '../components/common/LoadingSpinner';
import { ErrorState } from '../components/common/ErrorState';
import { EmptyState } from '../components/common/EmptyState';
import { Link } from 'react-router-dom';

export function ProjectPage() {
  const { projectId } = useParams<{ projectId: string }>();
  const { data: project, isLoading, error } = useProject(projectId);
  const { data: tables } = useTables(projectId);

  if (isLoading) return <LoadingSpinner />;
  if (error) return <ErrorState message={error.message} />;
  if (!project) return <EmptyState title="项目未找到" />;

  return (
    <div className="p-6">
      <div className="mb-6">
        <h1 className="text-xl font-bold">{project.name}</h1>
        <p className="text-xs text-gray-400 mt-1 font-mono">{project.root}</p>
      </div>

      <h2 className="text-sm font-semibold text-gray-500 uppercase tracking-wider mb-3">数据表</h2>
      {(!tables || tables.length === 0) && (
        <EmptyState
          title="暂无数据"
          description="先导入一些 CSV 数据吧"
        />
      )}
      {tables && tables.length > 0 && (
        <div className="grid gap-3 grid-cols-1 md:grid-cols-2 xl:grid-cols-3">
          {tables.map((t) => (
            <Link
              key={t.table_name}
              to={`/projects/${projectId}/schema/${t.table_name}`}
              className="bg-white border border-gray-200 rounded-lg p-4 hover:border-indigo-300 transition-colors flex items-center justify-between"
            >
              <div>
                <span className="font-medium text-gray-900">{t.table_name}</span>
                <span className="text-xs text-gray-400 ml-2">{t.field_count} 个字段</span>
              </div>
              {t.estimated_rows != null && (
                <span className="text-xs text-gray-400">
                  ~{t.estimated_rows.toLocaleString()} 行
                </span>
              )}
            </Link>
          ))}
        </div>
      )}
    </div>
  );
}
