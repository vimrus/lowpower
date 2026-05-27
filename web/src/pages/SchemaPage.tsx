import { useParams } from 'react-router-dom';
import { useTableProfile } from '../hooks/useTables';
import { useSemanticRoles, useConfirmSemanticRole, useClearSemanticRole } from '../hooks/useSemanticRoles';
import { LoadingSpinner } from '../components/common/LoadingSpinner';
import { ErrorState } from '../components/common/ErrorState';
import { EmptyState } from '../components/common/EmptyState';
import { SEMANTIC_ROLES } from '../types/semantic';

export function SchemaPage() {
  const { projectId, tableName } = useParams<{ projectId: string; tableName: string }>();
  const { data: profile, isLoading, error } = useTableProfile(projectId, tableName);
  const { data: roles } = useSemanticRoles(projectId, tableName);
  const confirmRole = useConfirmSemanticRole(projectId!, tableName!);
  const clearRole = useClearSemanticRole(projectId!, tableName!);

  if (isLoading) return <LoadingSpinner />;
  if (error) return <ErrorState message={error.message} />;
  if (!profile) return <EmptyState title="表未找到" />;

  const roleMap = new Map(roles?.map((r) => [r.column_name, r]));

  return (
    <div className="p-6 max-w-2xl">
      <div className="mb-6">
        <h1 className="text-xl font-bold">{tableName}</h1>
        <p className="text-sm text-gray-500 mt-1">
          {profile.estimated_rows != null ? `约 ${profile.estimated_rows.toLocaleString()} 行` : ''}
          {', '}{profile.fields.length} 个字段
        </p>
      </div>

      <h2 className="text-sm font-semibold text-gray-500 uppercase tracking-wider mb-3">字段列表</h2>
      <div className="space-y-2">
        {profile.fields.map((field) => {
          const role = roleMap.get(field.name);
          return (
            <div
              key={field.name}
              className="bg-white border border-gray-200 rounded-lg p-3 flex items-center justify-between"
            >
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2 flex-wrap">
                  <span className="font-mono text-sm font-medium">{field.name}</span>
                  <span className="text-xs bg-gray-100 text-gray-600 px-2 py-0.5 rounded">
                    {field.data_type}
                  </span>
                  {role?.confirmed_role && (
                    <span className="text-xs bg-green-100 text-green-700 px-2 py-0.5 rounded">
                      {role.confirmed_role}
                    </span>
                  )}
                  {role?.suggested_role && !role?.confirmed_by_user && (
                    <span className="text-xs bg-yellow-100 text-yellow-700 px-2 py-0.5 rounded">
                      建议: {role.suggested_role}
                    </span>
                  )}
                </div>
                {role?.reason && (
                  <p className="text-xs text-gray-400 mt-1 truncate">{role.reason}</p>
                )}
              </div>
              <div className="shrink-0 ml-3">
                <select
                  value={role?.confirmed_role || ''}
                  onChange={(e) => {
                    const val = e.target.value;
                    if (val) {
                      confirmRole.mutate({ column_name: field.name, role: val });
                    } else {
                      clearRole.mutate(field.name);
                    }
                  }}
                  className="border border-gray-300 rounded px-2 py-1 text-xs focus:outline-none focus:ring-2 focus:ring-indigo-500"
                >
                  <option value="">未设置</option>
                  {SEMANTIC_ROLES.map((r) => (
                    <option key={r.value} value={r.value}>
                      {r.label}
                    </option>
                  ))}
                </select>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
