interface Props {
  status: string;
  sql: string | null;
  text: string;
  result: string | null;
  isDone: boolean;
  error: string | null;
}

export function AskStreamView({ status, sql, text, result, isDone, error }: Props) {
  return (
    <div className="space-y-4">
      {error && (
        <div className="bg-red-50 border border-red-200 rounded-lg p-4 text-red-700 text-sm">
          {error}
        </div>
      )}
      {status && (
        <div className="text-sm text-gray-500 flex items-center gap-2">
          {!isDone && <span className="animate-pulse">●</span>}
          {status}
        </div>
      )}
      {sql && (
        <div className="bg-gray-900 text-gray-100 rounded-lg p-4 overflow-x-auto">
          <pre className="text-sm font-mono">{sql}</pre>
        </div>
      )}
      {text && (
        <div className="prose prose-sm max-w-none text-gray-700 whitespace-pre-wrap">
          {text}
        </div>
      )}
      {result && isDone && (
        <details className="bg-gray-50 rounded-lg p-4">
          <summary className="text-sm text-gray-500 cursor-pointer">查看完整结果</summary>
          <pre className="text-xs mt-2 overflow-x-auto">{result}</pre>
        </details>
      )}
    </div>
  );
}
