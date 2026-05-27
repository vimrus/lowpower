import { useNavigate } from 'react-router-dom';
import { useProjects, useCreateProject, useDeleteProject } from '../hooks/useProjects';
import { useState } from 'react';
import { LoadingSpinner } from '../components/common/LoadingSpinner';
import { ErrorState } from '../components/common/ErrorState';
import { EmptyState } from '../components/common/EmptyState';

export function DashboardPage() {
  const { data: projects, isLoading, error } = useProjects();
  const createProject = useCreateProject();
  const deleteProject = useDeleteProject();
  const navigate = useNavigate();
  const [name, setName] = useState('');
  const [showCreate, setShowCreate] = useState(false);

  return (
    <div className="p-6">
      <div className="flex items-center justify-between mb-6">
        <div>
          <h1 className="text-2xl font-bold">项目</h1>
          <p className="text-sm text-gray-500 mt-1">管理工作区的数据分析项目</p>
        </div>
        <button
          onClick={() => setShowCreate(true)}
          className="bg-indigo-600 text-white px-4 py-2 rounded-lg text-sm hover:bg-indigo-700 transition-colors"
        >
          新建项目
        </button>
      </div>

      {showCreate && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (name.trim()) {
              createProject.mutate({ name: name.trim() }, {
                onSuccess: () => { setName(''); setShowCreate(false); },
              });
            }
          }}
          className="mb-6 bg-white border rounded-lg p-4 flex gap-2 max-w-lg"
        >
          <input
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="项目名称"
            className="flex-1 border border-gray-300 rounded-lg px-3 py-2 text-sm focus:outline-none focus:ring-2 focus:ring-indigo-500"
            autoFocus
          />
          <button type="submit" className="bg-indigo-600 text-white px-4 py-2 rounded-lg text-sm">
            创建
          </button>
          <button
            type="button"
            onClick={() => setShowCreate(false)}
            className="text-gray-500 text-sm"
          >
            取消
          </button>
        </form>
      )}

      {isLoading && <LoadingSpinner />}
      {error && <ErrorState message={error.message} />}
      {projects && projects.length === 0 && !showCreate && (
        <EmptyState title="暂无项目" description="点击上方按钮创建第一个项目" />
      )}
      {projects && projects.length > 0 && (
        <div className="grid gap-4 grid-cols-1 md:grid-cols-2 xl:grid-cols-3">
          {projects.map((p) => (
            <div
              key={p.id}
              className="bg-white border border-gray-200 rounded-lg p-4 hover:border-indigo-300 cursor-pointer transition-colors"
              onClick={() => navigate(`/projects/${p.id}`)}
            >
              <div className="flex items-center justify-between">
                <h2 className="font-semibold text-gray-900">{p.name}</h2>
                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    if (confirm('确认删除？')) deleteProject.mutate(p.id);
                  }}
                  className="text-red-400 hover:text-red-600 text-xs transition-colors"
                >
                  删除
                </button>
              </div>
              <p className="text-xs text-gray-400 mt-1 font-mono truncate">{p.root}</p>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
