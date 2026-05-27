import { useParams } from 'react-router-dom';
import { useAskStream } from '../hooks/useAskStream';
import { AskInput } from '../components/analysis/AskInput';
import { AskStreamView } from '../components/analysis/AskStreamView';

export function AnalysisPage() {
  const { projectId } = useParams<{ projectId: string }>();
  const { status, sql, text, result, isDone, error, ask } = useAskStream(projectId);

  return (
    <div className="p-6 max-w-3xl">
      <h1 className="text-xl font-bold mb-6">自然语言分析</h1>
      <AskInput onAsk={ask} disabled={!isDone && !!status} />
      <div className="mt-4">
        <AskStreamView
          status={status}
          sql={sql}
          text={text}
          result={result}
          isDone={isDone}
          error={error}
        />
      </div>
    </div>
  );
}
