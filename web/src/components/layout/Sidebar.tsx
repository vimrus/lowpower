import { Link, useLocation, useParams } from 'react-router-dom';
import { useProjects } from '../../hooks/useProjects';
import { useSidebarStore } from '../../stores/sidebar';
import { cn } from '../../lib/cn';

function DashboardIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
      <rect x="1" y="1" width="6" height="6" rx="1" stroke="currentColor" strokeWidth="1.5" />
      <rect x="9" y="1" width="6" height="6" rx="1" stroke="currentColor" strokeWidth="1.5" />
      <rect x="1" y="9" width="6" height="6" rx="1" stroke="currentColor" strokeWidth="1.5" />
      <rect x="9" y="9" width="6" height="6" rx="1" stroke="currentColor" strokeWidth="1.5" />
    </svg>
  );
}

function TableIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
      <rect x="1" y="1" width="14" height="14" rx="1" stroke="currentColor" strokeWidth="1.5" />
      <line x1="5.5" y1="1" x2="5.5" y2="15" stroke="currentColor" strokeWidth="1" />
      <line x1="10.5" y1="1" x2="10.5" y2="15" stroke="currentColor" strokeWidth="1" />
      <line x1="1" y1="5.5" x2="15" y2="5.5" stroke="currentColor" strokeWidth="1" />
      <line x1="1" y1="10.5" x2="15" y2="10.5" stroke="currentColor" strokeWidth="1" />
    </svg>
  );
}

function AnalysisIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
      <rect x="1" y="11" width="3" height="4" rx="0.5" stroke="currentColor" strokeWidth="1.5" />
      <rect x="6.5" y="7" width="3" height="8" rx="0.5" stroke="currentColor" strokeWidth="1.5" />
      <rect x="12" y="2" width="3" height="13" rx="0.5" stroke="currentColor" strokeWidth="1.5" />
    </svg>
  );
}

function HistoryIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
      <circle cx="8" cy="8" r="6.5" stroke="currentColor" strokeWidth="1.5" />
      <polyline points="8,4 8,8 11,10" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
    </svg>
  );
}

function ImportIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
      <path d="M8 1.5v9M4.5 7L8 10.5 11.5 7" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
      <path d="M1 13.5h14" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
    </svg>
  );
}

function SettingsIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
      <circle cx="8" cy="8" r="2.5" stroke="currentColor" strokeWidth="1.5" />
      <path d="M8 1v2M8 13v2M2.3 3l1.4 1.4M12.3 11.6l1.4 1.4M1 8h2M13 8h2M2.3 13l1.4-1.4M12.3 4.4l1.4-1.4" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
    </svg>
  );
}

function ChevronDown() {
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" fill="none">
      <path d="M3 4.5l3 3 3-3" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
    </svg>
  );
}

interface NavItem {
  label: string;
  path: string;
  icon: React.ReactNode;
}

export function Sidebar() {
  const location = useLocation();
  const { projectId: routeProjectId } = useParams<{ projectId: string }>();
  const { data: projects } = useProjects();
  const { collapsed, toggleCollapsed } = useSidebarStore();

  const isProjectPage = location.pathname.includes('/projects/');
  const projectId = routeProjectId ?? null;

  const currentProject = projectId
    ? projects?.find((p) => p.id === projectId)
    : null;

  const projectNavItems: NavItem[] = projectId
    ? [
        { label: '概览', path: `/projects/${projectId}`, icon: <DashboardIcon /> },
        { label: '导入', path: `/projects/${projectId}/import`, icon: <ImportIcon /> },
        { label: '分析', path: `/projects/${projectId}/analysis`, icon: <AnalysisIcon /> },
        { label: '历史', path: `/projects/${projectId}/history`, icon: <HistoryIcon /> },
      ]
    : [];

  const workspaceNavItems: NavItem[] = [
    { label: '项目列表', path: '/', icon: <DashboardIcon /> },
  ];

  const navItems = isProjectPage ? projectNavItems : workspaceNavItems;

  function isActive(path: string) {
    if (path === '/') return location.pathname === '/';
    return location.pathname.startsWith(path);
  }

  return (
    <aside
      className={cn(
        'flex flex-col border-r border-gray-200 bg-gray-50/50 shrink-0 transition-all duration-200',
        collapsed ? 'w-16' : 'w-56',
      )}
    >
      {/* Logo */}
      <div className="flex items-center gap-2 px-4 h-12 shrink-0 border-b border-gray-200">
        {!collapsed && (
          <Link to="/" className="text-base font-bold text-indigo-600 tracking-tight">
            Growthing
          </Link>
        )}
        <button
          onClick={toggleCollapsed}
          className={cn(
            'text-gray-400 hover:text-gray-600 transition-colors',
            collapsed ? 'mx-auto' : 'ml-auto',
          )}
        >
          <svg width="14" height="14" viewBox="0 0 14 14" fill="none">
            <path d="M5 3l4 4-4 4" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
          </svg>
        </button>
      </div>

      {/* Project selector (when in project context) */}
      {isProjectPage && currentProject && !collapsed && (
        <div className="px-3 py-2 border-b border-gray-200">
          <div className="flex items-center gap-1.5 text-xs text-gray-500 mb-1">
            <span className="w-1.5 h-1.5 rounded-full bg-green-400" />
            当前项目
          </div>
          <div className="flex items-center justify-between">
            <span className="text-sm font-medium text-gray-900 truncate">
              {currentProject.name}
            </span>
            <ChevronDown />
          </div>
        </div>
      )}

      {isProjectPage && currentProject && collapsed && (
        <div className="flex justify-center py-2 border-b border-gray-200">
          <span className="w-1.5 h-1.5 rounded-full bg-green-400" />
        </div>
      )}

      {/* Navigation */}
      <nav className="flex-1 overflow-y-auto py-2">
        {navItems.map((item) => (
          <Link
            key={item.path}
            to={item.path}
            className={cn(
              'flex items-center gap-3 mx-2 px-3 py-2 rounded-lg text-sm transition-colors',
              isActive(item.path)
                ? 'bg-indigo-50 text-indigo-700 font-medium'
                : 'text-gray-600 hover:bg-gray-100',
              collapsed && 'justify-center mx-2 px-0',
            )}
            title={collapsed ? item.label : undefined}
          >
            <span className="shrink-0">{item.icon}</span>
            {!collapsed && <span className="truncate">{item.label}</span>}
          </Link>
        ))}
      </nav>

      {/* Footer */}
      <div className="border-t border-gray-200 py-2">
        <Link
          to="/"
          className={cn(
            'flex items-center gap-3 mx-2 px-3 py-2 rounded-lg text-sm text-gray-500 hover:bg-gray-100 transition-colors',
            collapsed && 'justify-center mx-2 px-0',
          )}
          title={collapsed ? '设置' : undefined}
        >
          <SettingsIcon />
          {!collapsed && <span>设置</span>}
        </Link>
      </div>
    </aside>
  );
}
