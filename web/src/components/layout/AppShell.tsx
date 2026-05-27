import { Outlet, useLocation, useParams } from 'react-router-dom';
import { Sidebar } from './Sidebar';
import { useProject } from '../../hooks/useProjects';

function Breadcrumb() {
  const location = useLocation();
  const { projectId } = useParams<{ projectId: string }>();
  const { data: project } = useProject(projectId);

  if (location.pathname === '/') {
    return <span className="text-sm text-gray-500">项目列表</span>;
  }

  const segments: { label: string; path: string }[] = [];

  if (projectId) {
    segments.push({
      label: project?.name ?? '项目',
      path: `/projects/${projectId}`,
    });
  }

  const pathParts = location.pathname.replace(/\/$/, '').split('/');
  const last = pathParts[pathParts.length - 1];
  if (last && last !== projectId) {
    const labelMap: Record<string, string> = {
      import: '导入',
      analysis: '分析',
      history: '历史',
      schema: '表结构',
    };
    segments.push({ label: labelMap[last] ?? last, path: location.pathname });
  }

  return (
    <div className="flex items-center gap-1 text-sm">
      {segments.map((seg, i) => (
        <span key={seg.path} className="flex items-center gap-1">
          {i > 0 && <span className="text-gray-300">/</span>}
          {i === segments.length - 1 ? (
            <span className="text-gray-900 font-medium">{seg.label}</span>
          ) : (
            <span className="text-gray-400">{seg.label}</span>
          )}
        </span>
      ))}
    </div>
  );
}

export function AppShell() {
  return (
    <div className="h-full flex">
      <Sidebar />
      <div className="flex-1 flex flex-col min-w-0">
        {/* Top bar */}
        <header className="h-12 shrink-0 border-b border-gray-200 bg-white flex items-center px-6 gap-4">
          <Breadcrumb />
        </header>

        {/* Workspace */}
        <main className="flex-1 overflow-auto bg-gray-50">
          <div className="h-full">
            <Outlet />
          </div>
        </main>
      </div>
    </div>
  );
}
