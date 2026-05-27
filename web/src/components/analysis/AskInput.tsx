import { useState } from 'react';

export function AskInput({ onAsk, disabled }: { onAsk: (q: string) => void; disabled?: boolean }) {
  const [q, setQ] = useState('');

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (q.trim()) {
          onAsk(q.trim());
          setQ('');
        }
      }}
      className="flex gap-2"
    >
      <input
        type="text"
        value={q}
        onChange={(e) => setQ(e.target.value)}
        placeholder="输入分析问题，如：最近30天新用户留存率？"
        className="flex-1 border border-gray-300 rounded-lg px-4 py-2 text-sm focus:outline-none focus:ring-2 focus:ring-indigo-500"
        disabled={disabled}
      />
      <button
        type="submit"
        disabled={disabled || !q.trim()}
        className="bg-indigo-600 text-white px-6 py-2 rounded-lg text-sm font-medium hover:bg-indigo-700 disabled:opacity-50"
      >
        提问
      </button>
    </form>
  );
}
